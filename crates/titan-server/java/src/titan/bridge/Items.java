package titan.bridge;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import net.kyori.adventure.text.Component;
import org.bukkit.Material;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.ItemFactory;
import org.bukkit.inventory.ItemFlag;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.ItemMeta;

/** Items as plugins hold them: what, how many, and everything the game keeps on them. */
public final class Items {
    static final ItemFactory FACTORY = Stub.of(ItemFactory.class, new Factory());
    static final String GAME = "minecraft:";

    private Items() { }

    static ItemStack stack(Material type, int amount) { return new Stack(type == null ? Material.AIR : type, amount).api(); }

    /** What is inside the stacks a plugin makes itself with {@code new}. */
    private static final java.lang.reflect.Field INSIDE = inside();

    private static java.lang.reflect.Field inside() {
        try {
            java.lang.reflect.Field f = ItemStack.class.getDeclaredField("craftDelegate");
            f.setAccessible(true);
            return f;
        } catch (ReflectiveOperationException | RuntimeException e) {
            return null;
        }
    }

    /** What is behind a stack a plugin hands over, whichever way it was made. */
    static Stack of(ItemStack stack) {
        if (stack == null) {
            return null;
        }
        if (Subclass.behind(stack) instanceof Stack mine) {
            return mine;
        }
        try {
            if (INSIDE != null && INSIDE.get(stack) instanceof ItemStack in && in != stack && Subclass.behind(in) instanceof Stack mine) {
                return mine;
            }
        } catch (IllegalAccessException e) {
            // as the plain thing it is, then
        }
        Stack plain = new Stack(stack.getType(), stack.getAmount());
        if (stack.hasItemMeta()) {
            plain.setItemMeta(stack.getItemMeta());
        }
        return plain;
    }

    /** Which material repairs which kind of gear. */
    private static final Map<String, Material> REPAIR_MATERIALS = Map.ofEntries(
        Map.entry("WOODEN", Material.OAK_PLANKS),
        Map.entry("STONE", Material.COBBLESTONE),
        Map.entry("IRON", Material.IRON_INGOT),
        Map.entry("CHAINMAIL", Material.IRON_INGOT),
        Map.entry("GOLDEN", Material.GOLD_INGOT),
        Map.entry("DIAMOND", Material.DIAMOND),
        Map.entry("NETHERITE", Material.NETHERITE_INGOT),
        Map.entry("LEATHER", Material.LEATHER));
    private static final Set<String> TOOLS = Set.of("SWORD", "PICKAXE", "AXE", "SHOVEL", "HOE");
    private static final Set<String> ARMORS = Set.of("HELMET", "CHESTPLATE", "LEGGINGS", "BOOTS", "HORSE_ARMOR");

    private static final Map<String, Material> NAMED = new java.util.concurrent.ConcurrentHashMap<>();

    static Material material(String name) {
        return name.isEmpty() ? Material.AIR : NAMED.computeIfAbsent(name, n -> { Material m = Material.matchMaterial(n); return m == null ? Material.AIR : m; });
    }

    /** A stack from the game's own data; null for nothing. */
    static Stack read(Object value) {
        Map<String, Object> m = value instanceof String text ? Nbt.readMap(text) : Nbt.map(value);
        Material type = material(String.valueOf(m.getOrDefault("id", "")));
        int count = (int) Nbt.number(m.get("count"), 1);
        if (type == Material.AIR || count <= 0) {
            return null;
        }
        Stack out = new Stack(type, count);
        if (m.get("components") instanceof Map<?, ?> parts && !parts.isEmpty()) {
            out.parts = new LinkedHashMap<>();
            parts.forEach((k, v) -> out.parts.put(full((String) k), v));
        }
        return out;
    }

    static ItemStack api(Stack stack) { return stack == null ? null : stack.api(); }

    private static String full(String name) { return name.indexOf(':') < 0 ? name.startsWith("!") ? "!" + GAME + name.substring(1) : GAME + name : name; }

    /** Whether two pieces of data say the same, whichever kind of number each was written with. */
    static boolean same(Object a, Object b) {
        if (a == b) return true;
        if (a == null || b == null) return false;
        if (a instanceof Boolean x) a = x ? 1 : 0;
        if (b instanceof Boolean x) b = x ? 1 : 0;
        if (a instanceof Number x && b instanceof Number y) return x.doubleValue() == y.doubleValue() || x.floatValue() == y.floatValue();
        if (a instanceof Map<?, ?> x && b instanceof Map<?, ?> y) {
            if (x.size() != y.size()) return false;
            for (Map.Entry<?, ?> e : x.entrySet()) if (!same(e.getValue(), y.get(e.getKey()))) return false;
            return true;
        }
        a = listed(a);
        b = listed(b);
        if (a instanceof List<?> x && b instanceof List<?> y) {
            if (x.size() != y.size()) return false;
            for (int i = 0; i < x.size(); i++) if (!same(x.get(i), y.get(i))) return false;
            return true;
        }
        return a.equals(b);
    }

    private static Object listed(Object a) { return a instanceof int[] n ? Arrays.stream(n).boxed().toList() : a instanceof long[] l ? Arrays.stream(l).boxed().toList() : a instanceof byte[] b ? bytes(b) : a; }

    /** What the game says of a kind of item: how many to a stack, how much wear it takes, what it feeds, how long it burns. */
    private static final int[][] FACTS = new int[Material.values().length][];

    static int[] facts(Material type) {
        int[] got = FACTS[type.ordinal()];
        if (got == null) {
            String[] w = Game.ask("item_is", type.isLegacy() ? "air" : type.getKey().getKey(), "").split(" ");
            got = new int[] {64, 0, 0, 0};
            for (int i = 0; i < 4 && w.length == 4; i++) got[i] = Integer.parseInt(w[i]);
            FACTS[type.ordinal()] = got;
        }
        return got;
    }

    static Enchantment enchantment(String name) { return Enchantment.getByKey(org.bukkit.NamespacedKey.fromString(name)); }

    public static final class Factory {
        public ItemMeta getItemMeta(Material type) { return type == Material.AIR ? null : Meta.of(type, new LinkedHashMap<>()).api; }
        public boolean isApplicable(ItemMeta meta, ItemStack stack) { return stack != null && isApplicable(meta, stack.getType()); }
        public boolean isApplicable(ItemMeta meta, Material type) { return type != null && type != Material.AIR; }
        public boolean equals(ItemMeta a, ItemMeta b) { return Objects.equals(Stub.behind(a), Stub.behind(b)); }
        public ItemMeta asMetaFor(ItemMeta meta, ItemStack stack) { return asMetaFor(meta, stack.getType()); }
        public ItemMeta asMetaFor(ItemMeta meta, Material type) { return Meta.of(type, Stub.behind(meta) instanceof Meta m ? Nbt.map(Nbt.copy(m.parts)) : new LinkedHashMap<>()).api; }
        public org.bukkit.Color getDefaultLeatherColor() { return org.bukkit.Color.fromRGB(0xA06540); }
        public ItemStack ensureServerConversions(ItemStack stack) { return stack; }
        public Component displayName(ItemStack stack) { return of(stack).displayName(); }
        public String getI18NDisplayName(ItemStack stack) { return of(stack).getI18NDisplayName(); }
        public net.kyori.adventure.text.event.HoverEvent<net.kyori.adventure.text.event.HoverEvent.ShowItem> asHoverEvent(ItemStack stack, java.util.function.UnaryOperator<net.kyori.adventure.text.event.HoverEvent.ShowItem> op) { return of(stack).asHoverEvent(op); }
        public Material getSpawnEgg(org.bukkit.entity.EntityType type) { return Material.matchMaterial(type.getKey().getKey() + "_spawn_egg"); }

        /** As {@code /give} has it: {@code diamond_sword[damage=3]}. */
        public ItemStack createItemStack(String what) {
            int cut = what.indexOf('[');
            Material type = Material.matchMaterial(cut < 0 ? what : what.substring(0, cut));
            if (type == null) {
                throw new IllegalArgumentException("No item is called " + what);
            }
            Stack out = new Stack(type, 1);
            if (cut >= 0) {
                String text = Game.ask("item_text", what, "");
                if (text.isEmpty()) {
                    throw new IllegalArgumentException("Not an item: " + what);
                }
                out = read(text);
            }
            return out.api();
        }
    }

    public static final class Stack {
        Material type;
        int amount;
        /** What the game keeps on it, by its names; null for nothing. */
        Map<String, Object> parts;
        private ItemStack api;
        private Slots home;
        private int slot;

        Stack(Material type, int amount) {
            this.type = type;
            this.amount = amount;
        }

        ItemStack api() {
            if (api == null) {
                api = Subclass.of(ItemStack.class, this);
            }
            return api;
        }

        Stack copy() {
            Stack out = new Stack(type, amount);
            out.parts = parts == null ? null : Nbt.map(Nbt.copy(parts));
            return out;
        }

        Stack livesIn(Slots home, int slot) {
            this.home = home;
            this.slot = slot;
            return this;
        }

        private void changed(Material was) {
            if (parts != null && parts.isEmpty()) {
                parts = null;
            }
            if (home != null) {
                home.changed(slot, was, this);
            }
        }

        /** It as the game writes it. */
        String text() {
            StringBuilder out = new StringBuilder("{id:\"").append(type.getKey()).append("\",count:").append(amount);
            if (parts != null) {
                out.append(",components:").append(Nbt.write(parts));
            }
            return out.append('}').toString();
        }

        boolean alike(Stack other) { return other != null && other.type == type && same(other.parts == null ? Map.of() : other.parts, parts == null ? Map.of() : parts); }

        private Meta meta() { return Meta.of(type, parts == null ? new LinkedHashMap<>() : Nbt.map(Nbt.copy(parts))); }
        private Meta look() { return Meta.of(type, parts == null ? new LinkedHashMap<>() : parts); }
        private void edit(java.util.function.Consumer<Meta> change) { if (type == Material.AIR) return; Meta m = meta(); change.accept(m); parts = m.parts; changed(type); }

        public Material getType() { return type; }
        public void setType(Material to) { Material was = type; type = to; if (to == Material.AIR) parts = null; changed(was); }
        public ItemStack withType(Material to) { Stack out = copy(); out.type = to; return out.api(); }
        public int getAmount() { return amount; }
        public void setAmount(int to) { if (amount != to) { amount = to; changed(type); } }
        public int getMaxStackSize() { Object own = parts == null ? null : parts.get("minecraft:max_stack_size"); return own instanceof Number n ? n.intValue() : facts(type)[0]; }
        public io.papermc.paper.inventory.ItemRarity getRarity() {
            org.bukkit.inventory.ItemRarity own = look().getRarity();
            return own == null ? io.papermc.paper.inventory.ItemRarity.COMMON : io.papermc.paper.inventory.ItemRarity.valueOf(own.name());
        }
        public boolean isEmpty() { return type == Material.AIR || amount <= 0; }
        public boolean hasItemMeta() { return parts != null; }
        public ItemMeta getItemMeta() { return type == Material.AIR ? null : meta().api; }
        public boolean setItemMeta(ItemMeta to) {
            if (type == Material.AIR) {
                return false;
            }
            parts = to != null && Stub.behind(to) instanceof Meta m ? Nbt.map(Nbt.copy(m.parts)) : null;
            changed(type);
            return true;
        }
        public boolean editMeta(java.util.function.Consumer<? super ItemMeta> change) { ItemMeta m = getItemMeta(); if (m == null) return false; change.accept(m); return setItemMeta(m); }
        public <M extends ItemMeta> boolean editMeta(Class<M> kind, java.util.function.Consumer<? super M> change) { ItemMeta m = getItemMeta(); if (!kind.isInstance(m)) return false; change.accept(kind.cast(m)); return setItemMeta(m); }

        public short getDurability() { return (short) look().getDamage(); }
        public void setDurability(short to) { edit(m -> m.setDamage(to)); }
        public ItemStack damage(int amount, org.bukkit.entity.LivingEntity entity) {
            Meta m = look();
            if (isEmpty() || amount <= 0 || m.isUnbreakable()) return api();
            int most = m.getMaxDamage();
            if (most <= 0) return api();
            int now = m.getDamage() + amount;
            if (now >= most) {
                setType(Material.AIR);
                setAmount(0);
            } else {
                edit(o -> o.setDamage(now));
            }
            return api();
        }
        public boolean isUnbreakable() { return look().isUnbreakable(); }
        public void setUnbreakable(boolean to) { edit(m -> m.setUnbreakable(to)); }
        public Map<Enchantment, Integer> getEnchantments() { return look().getEnchants(); }
        public boolean containsEnchantment(Enchantment e) { return look().hasEnchant(e); }
        public int getEnchantmentLevel(Enchantment e) { return look().getEnchantLevel(e); }
        public void addEnchantment(Enchantment e, int level) {
            if (level < e.getStartLevel() || level > e.getMaxLevel()) {
                throw new IllegalArgumentException("Enchantment level is either too low or too high (given " + level + ", bounds are " + e.getStartLevel() + " to " + e.getMaxLevel() + ")");
            }
            addUnsafeEnchantment(e, level);
        }
        public void addEnchantments(Map<Enchantment, Integer> all) { all.forEach(this::addEnchantment); }
        public void addUnsafeEnchantment(Enchantment e, int level) { edit(m -> m.addEnchant(e, level, true)); }
        public void addUnsafeEnchantments(Map<Enchantment, Integer> all) { all.forEach(this::addUnsafeEnchantment); }
        public int removeEnchantment(Enchantment e) { int had = getEnchantmentLevel(e); if (had > 0) edit(m -> m.removeEnchant(e)); return had; }
        public void removeEnchantments() { edit(Meta::removeEnchantments); }

        /** Enchants as an enchanting table would, at the given level. */
        public ItemStack enchantWithLevels(int levels, boolean allowTreasure, java.util.Random random) {
            if (levels <= 0 || isEmpty()) return api();
            java.util.Random rng = random == null ? new java.util.Random() : random;
            List<Enchantment> candidates = new ArrayList<>();
            for (Enchantment e : Enchantment.values()) {
                if (!allowTreasure && e.isTreasure()) continue;
                try {
                    if (e.canEnchantItem(api())) candidates.add(e);
                } catch (RuntimeException ex) {
                    // this enchantment does not know this stack
                }
            }
            if (candidates.isEmpty()) return api();
            int count = Math.max(1, Math.min(3, levels / 10 + 1));
            for (int i = 0; i < count && !candidates.isEmpty(); i++) {
                Enchantment e = candidates.get(rng.nextInt(candidates.size()));
                int max = e.getMaxLevel();
                int level = Math.max(e.getStartLevel(), Math.min(max, Math.max(1, levels / 10 + 1 + rng.nextInt(Math.max(1, max)))));
                addUnsafeEnchantment(e, level);
                candidates.remove(e);
            }
            return api();
        }

        public int getMaxItemUseDuration() {
            Object own = parts == null ? null : parts.get("minecraft:max_use_duration");
            if (own instanceof Number n) return n.intValue();
            String name = type.name();
            if (name.equals("CROSSBOW")) return 18;
            if (name.endsWith("_BOW") || name.equals("TRIDENT") || name.equals("SPYGLASS")) return 20;
            if (name.equals("SHIELD")) return 10;
            return look().hasFood() ? 32 : 0;
        }
        public int getMaxItemUseDuration(org.bukkit.entity.LivingEntity entity) { return getMaxItemUseDuration(); }

        public boolean isRepairableBy(ItemStack other) { return repairableBy(other); }
        public boolean canRepair(ItemStack other) { return repairableBy(other); }
        private boolean repairableBy(ItemStack other) {
            Stack fix = of(other);
            if (fix == null || fix.isEmpty()) return false;
            String name = type.name();
            if (name.equals("ELYTRA")) return fix.type == Material.PHANTOM_MEMBRANE;
            if (name.equals("TURTLE_HELMET")) return fix.type == Material.TURTLE_SCUTE;
            for (Map.Entry<String, Material> e : REPAIR_MATERIALS.entrySet()) {
                String prefix = e.getKey() + "_";
                if (!name.startsWith(prefix)) continue;
                String kind = name.substring(prefix.length());
                if (!TOOLS.contains(kind) && !ARMORS.contains(kind)) continue;
                Material needed = e.getValue();
                if (needed == Material.OAK_PLANKS) return fix.type.name().endsWith("_PLANKS") || fix.type == Material.OAK_PLANKS;
                return fix.type == needed;
            }
            return false;
        }

        public List<String> getLore() { return look().getLore(); }
        public void setLore(List<String> to) { edit(m -> m.setLore(to)); }
        public List<Component> lore() { return look().lore(); }
        public void lore(List<? extends Component> to) { edit(m -> m.lore(to)); }
        public void addItemFlags(ItemFlag... flags) { edit(m -> m.addItemFlags(flags)); }
        public void removeItemFlags(ItemFlag... flags) { edit(m -> m.removeItemFlags(flags)); }
        public Set<ItemFlag> getItemFlags() { return look().getItemFlags(); }
        public boolean hasItemFlag(ItemFlag flag) { return look().hasItemFlag(flag); }
        public io.papermc.paper.persistence.PersistentDataContainerView getPersistentDataContainer() { return meta().getPersistentDataContainer(); }
        public boolean editPersistentDataContainer(java.util.function.Consumer<org.bukkit.persistence.PersistentDataContainer> change) { if (type == Material.AIR) return false; edit(m -> change.accept(m.getPersistentDataContainer())); return true; }

        public ItemStack asOne() { return asQuantity(1); }
        public ItemStack asQuantity(int n) { Stack out = copy(); out.amount = n; return out.api(); }
        public ItemStack add() { return add(1); }
        public ItemStack add(int n) { setAmount(Math.min(getMaxStackSize(), amount + n)); return api(); }
        public ItemStack subtract() { return subtract(1); }
        public ItemStack subtract(int n) { setAmount(Math.max(0, amount - n)); return api(); }
        public boolean isSimilar(ItemStack other) { return other != null && alike(of(other)); }

        private Component called() { Component own = look().customName(); if (own == null) own = look().itemName(); return own == null ? Component.translatable(translationKey()) : own; }
        public Component effectiveName() { return called(); }
        public Component displayName() { return Component.text("[").append(called()).append(Component.text("]")).hoverEvent(asHoverEvent(java.util.function.UnaryOperator.identity())); }
        public String getI18NDisplayName() { return type.name().charAt(0) + type.name().substring(1).toLowerCase(java.util.Locale.ROOT).replace('_', ' '); }
        public net.kyori.adventure.text.event.HoverEvent<net.kyori.adventure.text.event.HoverEvent.ShowItem> asHoverEvent(java.util.function.UnaryOperator<net.kyori.adventure.text.event.HoverEvent.ShowItem> op) {
            return net.kyori.adventure.text.event.HoverEvent.showItem(op.apply(net.kyori.adventure.text.event.HoverEvent.ShowItem.showItem(type.getKey(), Math.max(1, amount))));
        }
        public String translationKey() { return (type.isBlock() ? "block." : "item.") + "minecraft." + type.getKey().getKey(); }
        public String getTranslationKey() { return translationKey(); }
        public ItemStack ensureServerConversions() { return api(); }
        public org.bukkit.material.MaterialData getData() { return new org.bukkit.material.MaterialData(type); }
        public void setData(org.bukkit.material.MaterialData to) { setType(to == null ? Material.AIR : to.getItemType()); }

        /** As Paper has it in a config file: each of its parts as text. */
        public Map<String, Object> serialize() {
            Map<String, Object> out = new LinkedHashMap<>();
            out.put("DataVersion", Integer.parseInt(Host.backend.setting("data_version")));
            out.put("id", type.getKey().toString());
            out.put("count", amount);
            if (parts != null) {
                Map<String, Object> all = new LinkedHashMap<>();
                parts.forEach((k, v) -> all.put(k, Nbt.write(v)));
                out.put("components", all);
            }
            out.put("schema_version", 1);
            return out;
        }

        private Map<String, Object> whole() { Map<String, Object> out = Nbt.readMap(text()); out.put("DataVersion", Integer.parseInt(Host.backend.setting("data_version"))); return out; }
        public byte[] serializeAsBytes() { if (isEmpty()) throw new IllegalArgumentException("Nothing cannot be written"); return Nbt.pack(whole()); }

        public ItemStack clone() { return copy().api(); }
        @Override public boolean equals(Object other) { Stack o = other instanceof Stack s ? s : other instanceof ItemStack i ? of(i) : null; return o != null && o.amount == amount && alike(o); }
        @Override public int hashCode() { return type.hashCode() * 31 + amount; }
        @Override public String toString() { return "ItemStack{" + type + " x " + amount + (parts == null ? "" : ", " + Nbt.write(parts)) + "}"; }
    }

    /** What {@link Stack#serialize} wrote, read back; or how it was before that ({@code type}, {@code amount}, {@code meta}). */
    static ItemStack deserialize(Map<String, Object> from) {
        if (from.containsKey("id")) {
            Stack out = new Stack(material(String.valueOf(from.get("id"))), (int) Nbt.number(from.get("count"), 1));
            if (from.get("components") instanceof Map<?, ?> all && !all.isEmpty()) {
                out.parts = new LinkedHashMap<>();
                all.forEach((k, v) -> { Object read = v instanceof String text ? Nbt.read(text) : v; if (read != null) out.parts.put(full((String) k), read); });
            }
            return out.api();
        }
        Stack out = new Stack(material(String.valueOf(from.getOrDefault("type", ""))), (int) Nbt.number(from.get("amount"), 1));
        if (from.get("meta") instanceof ItemMeta meta) {
            out.setItemMeta(meta);
        }
        return out.api();
    }

    static ItemStack unpack(byte[] bytes) {
        try {
            Stack out = read(Nbt.unpack(bytes));
            return out == null ? stack(Material.AIR, 0) : out.api();
        } catch (java.io.IOException e) {
            throw new IllegalArgumentException("Not an item", e);
        }
    }

    // ---- What ItemStack does as a type, rather than on one stack ----

    public static ItemStack of(Material type, int amount) { return stack(type, amount); }

    public static ItemStack empty() { return stack(Material.AIR, 0); }

    public static ItemStack deserializeBytes(byte[] bytes) { return unpack(bytes); }

    public static byte[] serializeItemsAsBytes(java.util.Collection<ItemStack> items) {
        List<Object> all = new ArrayList<>();
        if (items != null) {
            for (ItemStack one : items) {
                Stack mine = of(one);
                if (mine != null && !mine.isEmpty()) {
                    all.add(Nbt.readMap(mine.text()));
                }
            }
        }
        Map<String, Object> out = new LinkedHashMap<>();
        out.put("items", all);
        return Nbt.pack(out);
    }

    public static byte[] serializeItemsAsBytes(ItemStack[] items) {
        return serializeItemsAsBytes(items == null ? null : Arrays.asList(items));
    }

    public static ItemStack[] deserializeItemsFromBytes(byte[] bytes) {
        try {
            Object root = Nbt.unpack(bytes);
            Map<String, Object> map = root instanceof String text ? Nbt.readMap(text) : Nbt.map(root);
            Object found = map.get("items");
            List<?> all = found instanceof List<?> many ? many : List.of();
            List<ItemStack> out = new ArrayList<>();
            for (Object one : all) {
                Stack mine = read(one);
                if (mine != null) out.add(mine.api());
            }
            return out.toArray(new ItemStack[0]);
        } catch (java.io.IOException e) {
            throw new IllegalArgumentException("Not items", e);
        }
    }

    private static List<Byte> bytes(byte[] b) { List<Byte> out = new ArrayList<>(b.length); for (byte one : b) out.add(one); return out; }
}
