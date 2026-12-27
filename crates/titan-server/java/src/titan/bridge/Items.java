package titan.bridge;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import net.kyori.adventure.text.Component;
import org.bukkit.Material;
import org.bukkit.inventory.ItemFactory;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.ItemMeta;

/** Items as plugins hold them: what, how many, and the name and lore a plugin gave it. */
public final class Items {
    static final ItemFactory FACTORY = Stub.of(ItemFactory.class, new Factory());

    private Items() { }

    static ItemStack stack(Material type, int amount) {
        return Subclass.of(ItemStack.class, new Stack(type == null ? Material.AIR : type, amount));
    }

    /** What is behind a stack a plugin hands over, whichever way it was made. */
    static Stack of(ItemStack stack) {
        if (stack == null) {
            return null;
        }
        if (Subclass.behind(stack) instanceof Stack mine) {
            return mine;
        }
        return new Stack(stack.getType(), stack.getAmount());
    }

    public static final class Factory {
        public ItemMeta getItemMeta(Material type) { return new Meta().api; }
        public boolean isApplicable(ItemMeta meta, ItemStack stack) { return true; }
        public boolean isApplicable(ItemMeta meta, Material type) { return true; }
        public boolean equals(ItemMeta a, ItemMeta b) { return java.util.Objects.equals(Stub.behind(a), Stub.behind(b)); }
        public ItemMeta asMetaFor(ItemMeta meta, ItemStack stack) { return meta; }
        public ItemMeta asMetaFor(ItemMeta meta, Material type) { return meta; }
        public ItemStack createItemStack(String what) { return stack(Material.matchMaterial(what.split("[\\[{]", 2)[0]), 1); }
    }

    public static final class Stack {
        Material type;
        int amount;
        Meta meta;

        Stack(Material type, int amount) {
            this.type = type;
            this.amount = amount;
        }

        public Material getType() { return type; }
        public void setType(Material to) { type = to; }
        public ItemStack withType(Material to) { ItemStack copy = clone(); of(copy).type = to; return copy; }
        public int getAmount() { return amount; }
        public void setAmount(int to) { amount = to; }
        public int getMaxStackSize() { return 64; }
        public boolean isEmpty() { return type == Material.AIR || amount <= 0; }
        public boolean hasItemMeta() { return meta != null; }
        public ItemMeta getItemMeta() { return (meta == null ? new Meta() : meta.copy()).api; }
        public boolean setItemMeta(ItemMeta to) { meta = to == null ? null : ((Meta) Stub.behind(to)).copy(); return true; }
        public boolean editMeta(java.util.function.Consumer<? super ItemMeta> change) { ItemMeta m = getItemMeta(); change.accept(m); return setItemMeta(m); }
        public Map<org.bukkit.enchantments.Enchantment, Integer> getEnchantments() { return Map.of(); }
        public boolean containsEnchantment(org.bukkit.enchantments.Enchantment e) { return false; }
        public int getEnchantmentLevel(org.bukkit.enchantments.Enchantment e) { return 0; }
        public ItemStack asOne() { return asQuantity(1); }
        public ItemStack asQuantity(int n) { ItemStack copy = clone(); of(copy).amount = n; return copy; }
        public ItemStack add() { return add(1); }
        public ItemStack add(int n) { amount = Math.min(64, amount + n); return null; }
        public ItemStack subtract() { return subtract(1); }
        public ItemStack subtract(int n) { amount = Math.max(0, amount - n); return null; }
        public boolean isSimilar(ItemStack other) { Stack o = of(other); return o != null && o.type == type && java.util.Objects.equals(o.meta, meta); }
        public Component displayName() { return meta != null && meta.name != null ? meta.name : Component.translatable(translationKey()); }
        public Component effectiveName() { return displayName(); }
        public String translationKey() { return (type.isBlock() ? "block." : "item.") + "minecraft." + type.getKey().getKey(); }
        public String getTranslationKey() { return translationKey(); }

        public ItemStack clone() {
            Stack copy = new Stack(type, amount);
            copy.meta = meta == null ? null : meta.copy();
            return Subclass.of(ItemStack.class, copy);
        }

        @Override public boolean equals(Object other) { Stack o = other instanceof ItemStack i ? of(i) : null; return o != null && o.type == type && o.amount == amount && java.util.Objects.equals(o.meta, meta); }
        @Override public int hashCode() { return type.hashCode() * 31 + amount; }
        @Override public String toString() { return "ItemStack{" + type + " x " + amount + "}"; }
    }

    public static final class Meta {
        Component name;
        List<Component> lore;
        /** Whether it shimmers as an enchanted thing does. */
        boolean glint;
        final ItemMeta api = Stub.of(ItemMeta.class, this);

        Meta copy() {
            Meta c = new Meta();
            c.name = name;
            c.lore = lore == null ? null : new ArrayList<>(lore);
            c.glint = glint;
            return c;
        }

        public boolean hasDisplayName() { return name != null; }
        public boolean hasCustomName() { return name != null; }
        public Component displayName() { return name; }
        public void displayName(Component to) { name = to; }
        public Component customName() { return name; }
        public void customName(Component to) { name = to; }
        public String getDisplayName() { return name == null ? "" : TitanPlayer.plain(name); }
        public void setDisplayName(String to) { name = to == null ? null : net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(to); }
        public boolean hasLore() { return lore != null && !lore.isEmpty(); }
        public List<Component> lore() { return lore == null ? null : new ArrayList<>(lore); }
        public void lore(List<? extends Component> to) { lore = to == null ? null : new ArrayList<>(to); }
        public List<String> getLore() { if (lore == null) return null; List<String> out = new ArrayList<>(); lore.forEach(l -> out.add(TitanPlayer.plain(l))); return out; }
        public void setLore(List<String> to) { if (to == null) { lore = null; return; } lore = new ArrayList<>(); to.forEach(l -> lore.add(net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(l))); }
        // Titan keeps no enchantments on a plugin's stack yet; one that is given any shimmers, which is what menus want of it.
        public boolean addEnchant(org.bukkit.enchantments.Enchantment what, int level, boolean anyLevel) { glint = true; return true; }
        public void setEnchantmentGlintOverride(Boolean to) { glint = Boolean.TRUE.equals(to); }
        public Boolean getEnchantmentGlintOverride() { return glint; }
        public boolean hasEnchantmentGlintOverride() { return glint; }
        public void addItemFlags(org.bukkit.inventory.ItemFlag... flags) { }
        public void removeItemFlags(org.bukkit.inventory.ItemFlag... flags) { }
        public java.util.Set<org.bukkit.inventory.ItemFlag> getItemFlags() { return new java.util.HashSet<>(); }
        public boolean hasItemFlag(org.bukkit.inventory.ItemFlag flag) { return false; }
        public boolean hasEnchants() { return glint; }
        public Map<org.bukkit.enchantments.Enchantment, Integer> getEnchants() { return new HashMap<>(); }
        public boolean isUnbreakable() { return false; }
        public ItemMeta clone() { return copy().api; }
        @Override public boolean equals(Object other) { return Stub.behind(other) instanceof Meta m && java.util.Objects.equals(m.name, name) && java.util.Objects.equals(m.lore, lore); }
        @Override public int hashCode() { return java.util.Objects.hash(name, lore); }
        @Override public String toString() { return "ItemMeta{" + (name == null ? "" : TitanPlayer.plain(name)) + "}"; }
    }
}
