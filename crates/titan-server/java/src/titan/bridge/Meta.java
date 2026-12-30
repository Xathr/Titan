package titan.bridge;

import com.google.common.collect.LinkedHashMultimap;
import com.google.common.collect.Multimap;
import java.util.ArrayList;
import java.util.Collection;
import java.util.EnumSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import org.bukkit.Color;
import org.bukkit.Material;
import org.bukkit.NamespacedKey;
import org.bukkit.attribute.Attribute;
import org.bukkit.attribute.AttributeModifier;
import org.bukkit.enchantments.Enchantment;
import org.bukkit.inventory.EquipmentSlot;
import org.bukkit.inventory.EquipmentSlotGroup;
import org.bukkit.inventory.ItemFlag;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.meta.BookMeta;
import org.bukkit.inventory.meta.ItemMeta;
import org.bukkit.persistence.PersistentDataContainer;
import org.bukkit.potion.PotionEffect;
import org.bukkit.potion.PotionEffectType;
import org.bukkit.potion.PotionType;

/** What is kept on an item, in the game's own parts, asked for and changed by the names plugins know. */
public final class Meta {
    final Material type;
    final Map<String, Object> parts;
    final ItemMeta api;

    private Meta(Material type, Map<String, Object> parts) {
        this.type = type;
        this.parts = parts;
        this.api = Stub.of(Kinds.of(type), this);
    }

    static Meta of(Material type, Map<String, Object> parts) { return new Meta(type, parts); }

    private Object part(String name) { return parts.get(Items.GAME + name); }
    private void part(String name, Object value) { if (value == null) parts.remove(Items.GAME + name); else parts.put(Items.GAME + name, value); }
    private boolean has(String name) { return parts.containsKey(Items.GAME + name); }
    private Map<String, Object> inside(String name) { return Nbt.map(part(name)); }
    /** Changes one thing in a part made of several; the part goes with its last. */
    private void inside(String name, String key, Object value) {
        Map<String, Object> m = inside(name);
        if (value == null) m.remove(key); else m.put(key, value);
        part(name, m.isEmpty() ? null : m);
    }
    @SuppressWarnings("unchecked")
    private static List<Object> list(Object value) {
        if (value instanceof int[] a) { List<Object> out = new ArrayList<>(); for (int v : a) out.add(v); return out; }
        return value instanceof List<?> l ? (List<Object>) l : new ArrayList<>();
    }
    private int number(String name, int otherwise) { return (int) Nbt.number(part(name), otherwise); }
    private void unit(String name, boolean to) { part(name, to ? new LinkedHashMap<String, Object>() : null); }

    // ---- Names and lore ----

    static String legacy(Component text) { return text == null ? "" : LegacyComponentSerializer.legacySection().serialize(text); }

    /** Words with section-sign codes: what is given a colour stands upright, as the game's own reading of them has it. */
    static Component words(String text) { return text == null ? null : upright(LegacyComponentSerializer.legacySection().deserialize(text)); }

    private static Component upright(Component c) {
        if (c.color() != null) {
            return c.decorationIfAbsent(net.kyori.adventure.text.format.TextDecoration.ITALIC, net.kyori.adventure.text.format.TextDecoration.State.FALSE);
        }
        return c.children().isEmpty() ? c : c.children(c.children().stream().map(Meta::upright).toList());
    }

    private Component text(String name) { return Nbt.words(part(name)); }
    private void text(String name, Component to) { part(name, to == null ? null : Nbt.of(to)); }

    public boolean hasCustomName() { return has("custom_name"); }
    public Component customName() { return text("custom_name"); }
    public void customName(Component to) { text("custom_name", to); }
    public boolean hasDisplayName() { return hasCustomName(); }
    public Component displayName() { return customName(); }
    public void displayName(Component to) { customName(to); }
    public String getDisplayName() { return legacy(customName()); }
    public void setDisplayName(String to) { customName(words(to)); }
    public net.md_5.bungee.api.chat.BaseComponent[] getDisplayNameComponent() { Component c = customName(); return c == null ? new net.md_5.bungee.api.chat.BaseComponent[0] : new Both().serialize(c); }
    public void setDisplayNameComponent(net.md_5.bungee.api.chat.BaseComponent[] to) { customName(to == null || to.length == 0 ? null : new Both().deserialize(to)); }
    public boolean hasItemName() { return has("item_name"); }
    public Component itemName() { return text("item_name"); }
    public void itemName(Component to) { text("item_name", to); }
    public String getItemName() { return legacy(itemName()); }
    public void setItemName(String to) { itemName(words(to)); }
    public boolean hasLocalizedName() { return false; }
    public String getLocalizedName() { return getDisplayName(); }

    public boolean hasLore() { return !list(part("lore")).isEmpty(); }
    public List<Component> lore() { if (!hasLore()) return null; List<Component> out = new ArrayList<>(); for (Object line : list(part("lore"))) out.add(Nbt.words(line)); return out; }
    public void lore(List<? extends Component> to) {
        if (to == null || to.isEmpty()) {
            part("lore", null);
            return;
        }
        List<Object> out = new ArrayList<>();
        for (Component line : to) out.add(Nbt.of(line == null ? Component.empty() : line));
        part("lore", out);
    }
    public List<String> getLore() { List<Component> all = lore(); if (all == null) return null; List<String> out = new ArrayList<>(); all.forEach(l -> out.add(legacy(l))); return out; }
    public void setLore(List<String> to) { if (to == null) { lore(null); return; } List<Component> out = new ArrayList<>(); to.forEach(l -> out.add(words(l == null ? "" : l))); lore(out); }
    public List<net.md_5.bungee.api.chat.BaseComponent[]> getLoreComponents() { List<Component> all = lore(); if (all == null) return List.of(); Both both = new Both(); List<net.md_5.bungee.api.chat.BaseComponent[]> out = new ArrayList<>(); for (Component line : all) out.add(both.serialize(line == null ? Component.empty() : line)); return out; }
    public void setLoreComponents(List<net.md_5.bungee.api.chat.BaseComponent[]> to) { if (to == null || to.isEmpty()) { lore(null); return; } Both both = new Both(); List<Component> out = new ArrayList<>(); for (net.md_5.bungee.api.chat.BaseComponent[] line : to) out.add(line == null ? Component.empty() : both.deserialize(line)); lore(out); }

    // ---- Enchantments ----

    private Map<Enchantment, Integer> levels(String name) {
        Map<Enchantment, Integer> out = new LinkedHashMap<>();
        inside(name).forEach((k, v) -> { Enchantment e = Items.enchantment(k); if (e != null) out.put(e, (int) Nbt.number(v, 1)); });
        return out;
    }

    private int level(String name, Enchantment e) { return e == null ? 0 : (int) Nbt.number(inside(name).get(e.getKey().toString()), 0); }

    private boolean level(String name, Enchantment e, int level, boolean any) {
        if (!any && (level < e.getStartLevel() || level > e.getMaxLevel())) {
            return false;
        }
        boolean fresh = level(name, e) != level;
        inside(name, e.getKey().toString(), level);
        return fresh;
    }

    private boolean without(String name, Enchantment e) { boolean had = level(name, e) > 0; if (had) inside(name, e.getKey().toString(), null); return had; }
    private boolean conflicts(String name, Enchantment e) { return levels(name).keySet().stream().anyMatch(o -> !o.equals(e) && o.conflictsWith(e)); }

    public boolean hasEnchants() { return !inside("enchantments").isEmpty(); }
    public boolean hasEnchant(Enchantment e) { return getEnchantLevel(e) > 0; }
    public int getEnchantLevel(Enchantment e) { return level("enchantments", e); }
    public Map<Enchantment, Integer> getEnchants() { return levels("enchantments"); }
    public boolean addEnchant(Enchantment e, int level, boolean any) { return level("enchantments", e, level, any); }
    public boolean removeEnchant(Enchantment e) { return without("enchantments", e); }
    public void removeEnchantments() { part("enchantments", null); }
    public boolean hasConflictingEnchant(Enchantment e) { return conflicts("enchantments", e); }
    public boolean hasStoredEnchants() { return !inside("stored_enchantments").isEmpty(); }
    public boolean hasStoredEnchant(Enchantment e) { return getStoredEnchantLevel(e) > 0; }
    public int getStoredEnchantLevel(Enchantment e) { return level("stored_enchantments", e); }
    public Map<Enchantment, Integer> getStoredEnchants() { return levels("stored_enchantments"); }
    public boolean addStoredEnchant(Enchantment e, int level, boolean any) { return level("stored_enchantments", e, level, any); }
    public boolean removeStoredEnchant(Enchantment e) { return without("stored_enchantments", e); }
    public boolean hasConflictingStoredEnchant(Enchantment e) { return conflicts("stored_enchantments", e); }

    // ---- What its tooltip leaves out ----

    private static final Map<ItemFlag, List<String>> HIDES = Map.of(
        ItemFlag.HIDE_ENCHANTS, List.of("enchantments"),
        ItemFlag.HIDE_ATTRIBUTES, List.of("attribute_modifiers"),
        ItemFlag.HIDE_UNBREAKABLE, List.of("unbreakable"),
        ItemFlag.HIDE_DESTROYS, List.of("can_break"),
        ItemFlag.HIDE_PLACED_ON, List.of("can_place_on"),
        ItemFlag.HIDE_ADDITIONAL_TOOLTIP, List.of("potion_contents", "fireworks", "firework_explosion", "written_book_content", "banner_patterns", "bundle_contents", "charged_projectiles", "container", "map_id", "instrument", "jukebox_playable", "ominous_bottle_amplifier", "suspicious_stew_effects", "tropical_fish_pattern", "pot_decorations", "bees", "block_state", "painting_variant", "chicken_variant"),
        ItemFlag.HIDE_DYE, List.of("dyed_color"),
        ItemFlag.HIDE_ARMOR_TRIM, List.of("trim"),
        ItemFlag.HIDE_STORED_ENCHANTS, List.of("stored_enchantments"));

    private void hide(boolean on, ItemFlag... flags) {
        List<Object> all = new ArrayList<>(list(inside("tooltip_display").get("hidden_components")));
        for (ItemFlag flag : flags) {
            for (String name : HIDES.getOrDefault(flag, List.of())) {
                all.remove(Items.GAME + name);
                if (on) all.add(Items.GAME + name);
            }
        }
        inside("tooltip_display", "hidden_components", all.isEmpty() ? null : all);
    }

    public void addItemFlags(ItemFlag... flags) { hide(true, flags); }
    public void removeItemFlags(ItemFlag... flags) { hide(false, flags); }
    public boolean hasItemFlag(ItemFlag flag) { List<String> names = HIDES.get(flag); return names != null && list(inside("tooltip_display").get("hidden_components")).contains(Items.GAME + names.get(0)); }
    public Set<ItemFlag> getItemFlags() { Set<ItemFlag> out = EnumSet.noneOf(ItemFlag.class); for (ItemFlag f : ItemFlag.values()) if (hasItemFlag(f)) out.add(f); return out; }
    public boolean isHideTooltip() { return Nbt.number(inside("tooltip_display").get("hide_tooltip"), 0) != 0; }
    public void setHideTooltip(boolean to) { inside("tooltip_display", "hide_tooltip", to ? (byte) 1 : null); }

    // ---- The rest that any item may have ----

    public boolean isUnbreakable() { return has("unbreakable"); }
    public void setUnbreakable(boolean to) { unit("unbreakable", to); }
    public boolean isGlider() { return has("glider"); }
    public void setGlider(boolean to) { unit("glider", to); }
    public boolean isFireResistant() { return String.valueOf(inside("damage_resistant").get("types")).equals("#minecraft:is_fire"); }
    public void setFireResistant(boolean to) { part("damage_resistant", to ? new LinkedHashMap<>(Map.of("types", "#minecraft:is_fire")) : null); }
    public boolean hasEnchantmentGlintOverride() { return has("enchantment_glint_override"); }
    public Boolean getEnchantmentGlintOverride() { return hasEnchantmentGlintOverride() ? Nbt.number(part("enchantment_glint_override"), 0) != 0 : null; }
    public void setEnchantmentGlintOverride(Boolean to) { part("enchantment_glint_override", to == null ? null : (byte) (to ? 1 : 0)); }
    public boolean hasMaxStackSize() { return has("max_stack_size"); }
    public int getMaxStackSize() { return number("max_stack_size", Items.facts(type)[0]); }
    public void setMaxStackSize(Integer to) { part("max_stack_size", to); }
    public boolean hasEnchantable() { return has("enchantable"); }
    public int getEnchantable() { return (int) Nbt.number(inside("enchantable").get("value"), 0); }
    public void setEnchantable(Integer to) { inside("enchantable", "value", to); }
    public boolean hasRarity() { return has("rarity"); }
    public org.bukkit.inventory.ItemRarity getRarity() { return hasRarity() ? org.bukkit.inventory.ItemRarity.valueOf(String.valueOf(part("rarity")).toUpperCase(java.util.Locale.ROOT)) : null; }
    public void setRarity(org.bukkit.inventory.ItemRarity to) { part("rarity", to == null ? null : to.name().toLowerCase(java.util.Locale.ROOT)); }

    private NamespacedKey key(String name) { return has(name) ? NamespacedKey.fromString(String.valueOf(part(name))) : null; }
    public boolean hasItemModel() { return has("item_model"); }
    public NamespacedKey getItemModel() { return key("item_model"); }
    public void setItemModel(NamespacedKey to) { part("item_model", to == null ? null : to.toString()); }
    public boolean hasTooltipStyle() { return has("tooltip_style"); }
    public NamespacedKey getTooltipStyle() { return key("tooltip_style"); }
    public void setTooltipStyle(NamespacedKey to) { part("tooltip_style", to == null ? null : to.toString()); }

    public boolean hasUseRemainder() { return has("use_remainder"); }
    public ItemStack getUseRemainder() { return Items.api(Items.read(part("use_remainder"))); }
    public void setUseRemainder(ItemStack to) { part("use_remainder", to == null ? null : Nbt.read(Items.of(to).text())); }

    public boolean hasFood() { return has("food"); }
    public org.bukkit.inventory.meta.components.FoodComponent getFood() { return hasFood() ? new Food(Nbt.map(Nbt.copy(part("food")))).api : null; }
    public void setFood(org.bukkit.inventory.meta.components.FoodComponent to) { part("food", to != null && Stub.behind(to) instanceof Food f ? Nbt.copy(f.parts) : null); }

    /** How much an item feeds, and whether it can be eaten at full hunger. */
    public static final class Food {
        final Map<String, Object> parts;
        final org.bukkit.inventory.meta.components.FoodComponent api = Stub.of(org.bukkit.inventory.meta.components.FoodComponent.class, this);
        Food(Map<String, Object> parts) { this.parts = parts; }
        public int getNutrition() { return (int) Nbt.number(parts.get("nutrition"), 0); }
        public void setNutrition(int to) { parts.put("nutrition", to); }
        public float getSaturation() { return (float) Nbt.number(parts.get("saturation"), 0); }
        public void setSaturation(float to) { parts.put("saturation", to); }
        public boolean canAlwaysEat() { return Nbt.number(parts.get("can_always_eat"), 0) != 0; }
        public void setCanAlwaysEat(boolean to) { parts.put("can_always_eat", (byte) (to ? 1 : 0)); }
    }

    public boolean hasUseCooldown() { return has("use_cooldown"); }
    public org.bukkit.inventory.meta.components.UseCooldownComponent getUseCooldown() { return hasUseCooldown() ? new Cooldown(Nbt.map(Nbt.copy(part("use_cooldown")))).api : null; }
    public void setUseCooldown(org.bukkit.inventory.meta.components.UseCooldownComponent to) { part("use_cooldown", to != null && Stub.behind(to) instanceof Cooldown c ? Nbt.copy(c.parts) : null); }

    /** How long an item waits before it can be used again. */
    public static final class Cooldown {
        final Map<String, Object> parts;
        final org.bukkit.inventory.meta.components.UseCooldownComponent api = Stub.of(org.bukkit.inventory.meta.components.UseCooldownComponent.class, this);
        Cooldown(Map<String, Object> parts) { this.parts = parts; }
        public float getCooldownSeconds() { return (float) Nbt.number(parts.get("seconds"), 0); }
        public void setCooldownSeconds(float to) { parts.put("seconds", to); }
        public NamespacedKey getCooldownGroup() { Object group = parts.get("cooldown_group"); return group == null ? null : NamespacedKey.fromString(String.valueOf(group)); }
        public void setCooldownGroup(NamespacedKey to) { if (to == null) parts.remove("cooldown_group"); else parts.put("cooldown_group", to.toString()); }
    }

    // A number from before 1.21.4 is the first of the floats.
    public boolean hasCustomModelData() { return !list(inside("custom_model_data").get("floats")).isEmpty(); }
    public int getCustomModelData() { List<Object> all = list(inside("custom_model_data").get("floats")); if (all.isEmpty()) throw new IllegalStateException("We don't have CustomModelData! Check hasCustomModelData first!"); return (int) Nbt.number(all.get(0), 0); }
    public void setCustomModelData(Integer to) { part("custom_model_data", to == null ? null : new LinkedHashMap<>(Map.of("floats", new ArrayList<>(List.of(to.floatValue()))))); }
    public boolean hasCustomModelDataComponent() { return has("custom_model_data"); }
    public org.bukkit.inventory.meta.components.CustomModelDataComponent getCustomModelDataComponent() { return new Model(Nbt.map(Nbt.copy(inside("custom_model_data")))).api; }
    public void setCustomModelDataComponent(org.bukkit.inventory.meta.components.CustomModelDataComponent to) { part("custom_model_data", to != null && Stub.behind(to) instanceof Model m ? Nbt.copy(m.parts) : null); }

    /** The numbers, words and colours a resource pack picks an item's look by. */
    public static final class Model {
        final Map<String, Object> parts;
        final org.bukkit.inventory.meta.components.CustomModelDataComponent api = Stub.of(org.bukkit.inventory.meta.components.CustomModelDataComponent.class, this);
        Model(Map<String, Object> parts) { this.parts = parts; }
        private void put(String key, List<?> to) { if (to.isEmpty()) parts.remove(key); else parts.put(key, new ArrayList<>(to)); }
        public List<Float> getFloats() { return list(parts.get("floats")).stream().map(v -> (float) Nbt.number(v, 0)).toList(); }
        public void setFloats(List<Float> to) { put("floats", to); }
        public List<Boolean> getFlags() { return list(parts.get("flags")).stream().map(v -> Nbt.number(v, 0) != 0).toList(); }
        public void setFlags(List<Boolean> to) { put("flags", to.stream().map(v -> (byte) (v ? 1 : 0)).toList()); }
        public List<String> getStrings() { return list(parts.get("strings")).stream().map(String::valueOf).toList(); }
        public void setStrings(List<String> to) { put("strings", to); }
        public List<Color> getColors() { return list(parts.get("colors")).stream().map(v -> Color.fromRGB((int) Nbt.number(v, 0) & 0xffffff)).toList(); }
        public void setColors(List<Color> to) { put("colors", to.stream().map(Color::asRGB).toList()); }
    }

    // ---- Wear ----

    public boolean hasDamage() { return getDamage() > 0; }
    public int getDamage() { return number("damage", 0); }
    public void setDamage(int to) { part("damage", to <= 0 ? null : to); }
    public boolean hasDamageValue() { return has("damage"); }
    public void resetDamage() { part("damage", null); }
    public boolean hasMaxDamage() { return has("max_damage"); }
    public int getMaxDamage() { return number("max_damage", Items.facts(type)[1]); }
    public void setMaxDamage(Integer to) { part("max_damage", to); }
    public boolean hasRepairCost() { return number("repair_cost", 0) > 0; }
    public int getRepairCost() { return number("repair_cost", 0); }
    public void setRepairCost(int to) { part("repair_cost", to <= 0 ? null : to); }

    // ---- Attributes ----

    private static final String[] WAYS = {"add_value", "add_multiplied_base", "add_multiplied_total"};

    static AttributeModifier modifier(Object of) {
        Map<String, Object> m = Nbt.map(of);
        int way = List.of(WAYS).indexOf(String.valueOf(m.get("operation")));
        EquipmentSlotGroup group = m.get("slot") == null ? EquipmentSlotGroup.ANY : EquipmentSlotGroup.getByName(String.valueOf(m.get("slot")));
        NamespacedKey key = NamespacedKey.fromString(String.valueOf(m.get("id")));
        return new AttributeModifier(key == null ? NamespacedKey.minecraft("unnamed") : key, Nbt.number(m.get("amount"), 0), AttributeModifier.Operation.values()[Math.max(0, way)], group == null ? EquipmentSlotGroup.ANY : group);
    }

    static Map<String, Object> modifier(AttributeModifier of) {
        Map<String, Object> m = new LinkedHashMap<>();
        m.put("id", of.getKey().toString());
        m.put("amount", of.getAmount());
        m.put("operation", WAYS[of.getOperation().ordinal()]);
        return m;
    }

    public boolean hasAttributeModifiers() { return !list(part("attribute_modifiers")).isEmpty(); }
    public Multimap<Attribute, AttributeModifier> getAttributeModifiers() {
        if (!hasAttributeModifiers()) {
            return null;
        }
        Multimap<Attribute, AttributeModifier> out = LinkedHashMultimap.create();
        for (Object one : list(part("attribute_modifiers"))) {
            NamespacedKey key = NamespacedKey.fromString(String.valueOf(Nbt.map(one).get("type")));
            Attribute what = key == null ? null : org.bukkit.Registry.ATTRIBUTE.get(key);
            if (what != null) out.put(what, modifier(one));
        }
        return out;
    }
    public Multimap<Attribute, AttributeModifier> getAttributeModifiers(EquipmentSlot slot) { Multimap<Attribute, AttributeModifier> out = LinkedHashMultimap.create(); if (hasAttributeModifiers()) getAttributeModifiers().forEach((a, m) -> { if (m.getSlotGroup().test(slot)) out.put(a, m); }); return out; }
    public Collection<AttributeModifier> getAttributeModifiers(Attribute what) { return hasAttributeModifiers() && getAttributeModifiers().containsKey(what) ? getAttributeModifiers().get(what) : null; }
    public boolean addAttributeModifier(Attribute what, AttributeModifier with) {
        List<Object> all = new ArrayList<>(list(part("attribute_modifiers")));
        String name = what.getKey().toString();
        for (Object one : all) {
            if (name.equals(Nbt.map(one).get("type")) && with.getKey().toString().equals(Nbt.map(one).get("id"))) {
                throw new IllegalArgumentException("Cannot register AttributeModifier. Modifier is already applied! " + with);
            }
        }
        Map<String, Object> m = modifier(with);
        m.put("type", name);
        if (with.getSlotGroup() != EquipmentSlotGroup.ANY) m.put("slot", with.getSlotGroup().toString());
        all.add(m);
        part("attribute_modifiers", all);
        return true;
    }
    public void setAttributeModifiers(Multimap<Attribute, AttributeModifier> to) { part("attribute_modifiers", null); if (to != null) to.forEach(this::addAttributeModifier); }
    private boolean modifiers(java.util.function.Predicate<Map<String, Object>> gone) { List<Object> all = new ArrayList<>(list(part("attribute_modifiers"))); boolean any = all.removeIf(one -> gone.test(Nbt.map(one))); if (any) part("attribute_modifiers", all.isEmpty() ? null : all); return any; }
    public boolean removeAttributeModifier(Attribute what) { return modifiers(m -> what.getKey().toString().equals(m.get("type"))); }
    public boolean removeAttributeModifier(EquipmentSlot slot) { return modifiers(m -> modifier((Object) m).getSlotGroup().test(slot)); }
    public boolean removeAttributeModifier(Attribute what, AttributeModifier with) { return modifiers(m -> what.getKey().toString().equals(m.get("type")) && with.getKey().toString().equals(m.get("id"))); }

    // ---- What plugins keep ----

    public PersistentDataContainer getPersistentDataContainer() {
        return new Pdc(Nbt.map(Nbt.copy(Nbt.map(inside("custom_data").get("PublicBukkitValues")))), kept -> inside("custom_data", "PublicBukkitValues", kept.isEmpty() ? null : Nbt.copy(kept))).api;
    }

    public String getAsString() { return Nbt.write(parts); }
    public String getAsComponentString() { StringBuilder out = new StringBuilder("["); parts.forEach((k, v) -> out.append(out.length() > 1 ? "," : "").append(k).append('=').append(Nbt.write(v))); return out.append(']').toString(); }
    public void setVersion(int version) { }
    public Map<String, Object> serialize() { Map<String, Object> out = new LinkedHashMap<>(); parts.forEach((k, v) -> out.put(k, Nbt.write(v))); return out; }

    // ---- Heads ----

    public boolean hasOwner() { return has("profile"); }
    public com.destroystokyo.paper.profile.PlayerProfile getPlayerProfile() { return hasOwner() ? Profile.read(part("profile")).api : null; }
    public void setPlayerProfile(com.destroystokyo.paper.profile.PlayerProfile to) { part("profile", to == null ? null : ((Profile) Stub.behind(to)).write()); }
    public org.bukkit.profile.PlayerProfile getOwnerProfile() { return getPlayerProfile(); }
    public void setOwnerProfile(org.bukkit.profile.PlayerProfile to) { setPlayerProfile((com.destroystokyo.paper.profile.PlayerProfile) to); }
    public String getOwner() { return hasOwner() ? Profile.read(part("profile")).name : null; }
    public boolean setOwner(String name) { part("profile", name == null ? null : new Profile(null, name).write()); return true; }
    public org.bukkit.OfflinePlayer getOwningPlayer() {
        if (!hasOwner()) return null;
        Profile p = Profile.read(part("profile"));
        return p.id != null ? Host.serverImpl.known(p.id, p.name) : p.name != null ? Host.server.getOfflinePlayer(p.name) : null;
    }
    public boolean setOwningPlayer(org.bukkit.OfflinePlayer to) { part("profile", to == null ? null : ((Profile) Stub.behind(Profile.of(to.getUniqueId(), to.getName()))).write()); return true; }
    public NamespacedKey getNoteBlockSound() { return key("note_block_sound"); }
    public void setNoteBlockSound(NamespacedKey to) { part("note_block_sound", to == null ? null : to.toString()); }

    // ---- Books ----

    private String book() { return type == Material.WRITABLE_BOOK ? "writable_book_content" : "written_book_content"; }
    private static Object raw(Object filtered) { return filtered instanceof Map<?, ?> m && m.containsKey("raw") ? m.get("raw") : filtered; }
    private void bound() {
        Map<String, Object> m = inside("written_book_content");
        if (type == Material.WRITTEN_BOOK) {
            m.putIfAbsent("title", "");
            m.putIfAbsent("author", "");
            part("written_book_content", m);
        }
    }
    public boolean hasTitle() { String t = getTitle(); return t != null && !t.isEmpty(); }
    public String getTitle() { Object t = raw(inside("written_book_content").get("title")); return t == null ? null : String.valueOf(t); }
    public boolean setTitle(String to) { if (to != null && to.length() > 32) return false; inside("written_book_content", "title", to == null ? "" : to); bound(); return true; }
    public Component title() { return getTitle() == null ? null : words(getTitle()); }
    public BookMeta title(Component to) { setTitle(to == null ? null : legacy(to)); return (BookMeta) api; }
    public boolean hasAuthor() { String a = getAuthor(); return a != null && !a.isEmpty(); }
    public String getAuthor() { Object a = inside("written_book_content").get("author"); return a == null ? null : String.valueOf(a); }
    public void setAuthor(String to) { inside("written_book_content", "author", to == null ? "" : to); bound(); }
    public Component author() { return getAuthor() == null ? null : words(getAuthor()); }
    public BookMeta author(Component to) { setAuthor(to == null ? null : legacy(to)); return (BookMeta) api; }
    public boolean hasGeneration() { return inside("written_book_content").containsKey("generation"); }
    public BookMeta.Generation getGeneration() { return BookMeta.Generation.values()[Math.max(0, Math.min(3, (int) Nbt.number(inside("written_book_content").get("generation"), 0)))]; }
    public void setGeneration(BookMeta.Generation to) { inside("written_book_content", "generation", to == null ? null : to.ordinal()); bound(); }
    public boolean hasPages() { return getPageCount() > 0; }
    public int getPageCount() { return list(inside(book()).get("pages")).size(); }
    public List<Component> pages() { List<Component> out = new ArrayList<>(); for (Object p : list(inside(book()).get("pages"))) out.add(type == Material.WRITABLE_BOOK ? Component.text(String.valueOf(raw(p))) : Nbt.words(raw(p))); return out; }
    public BookMeta pages(List<Component> to) {
        List<Object> out = new ArrayList<>();
        for (Component p : to) out.add(new LinkedHashMap<>(Map.of("raw", type == Material.WRITABLE_BOOK ? (Object) legacy(p) : Nbt.of(p == null ? Component.empty() : p))));
        inside(book(), "pages", out);
        bound();
        return (BookMeta) api;
    }
    public BookMeta pages(Component... to) { return pages(List.of(to)); }
    public Component page(int n) { return pages().get(n - 1); }
    public void page(int n, Component to) { List<Component> all = pages(); all.set(n - 1, to); pages(all); }
    public void addPages(Component... more) { List<Component> all = pages(); all.addAll(List.of(more)); pages(all); }
    public String getPage(int n) { return legacy(page(n)); }
    public void setPage(int n, String to) { page(n, LegacyComponentSerializer.legacySection().deserialize(to)); }
    public List<String> getPages() { return new ArrayList<>(pages().stream().map(Meta::legacy).toList()); }
    public void setPages(List<String> to) { pages(new ArrayList<>(to.stream().map(p -> (Component) LegacyComponentSerializer.legacySection().deserialize(p)).toList())); }
    public void setPages(String... to) { setPages(List.of(to)); }
    public void addPage(String... more) { List<String> all = getPages(); all.addAll(List.of(more)); setPages(all); }
    public BookMeta.Spigot spigot() { return new Pages(); }

    /** The older sort of text and the newer, one into the other. */
    private static final class Both {
        net.md_5.bungee.api.chat.BaseComponent[] serialize(Component one) { return net.md_5.bungee.chat.ComponentSerializer.parse(net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().serialize(one)); }
        Component deserialize(net.md_5.bungee.api.chat.BaseComponent... of) { return net.kyori.adventure.text.serializer.gson.GsonComponentSerializer.gson().deserialize(net.md_5.bungee.chat.ComponentSerializer.toString(of)); }
    }

    private final class Pages extends BookMeta.Spigot {
        private static Both both() { return new Both(); }
        @Override public net.md_5.bungee.api.chat.BaseComponent[] getPage(int n) { return both().serialize(page(n)); }
        @Override public void setPage(int n, net.md_5.bungee.api.chat.BaseComponent... to) { page(n, both().deserialize(to)); }
        @Override public List<net.md_5.bungee.api.chat.BaseComponent[]> getPages() { return new ArrayList<>(pages().stream().map(p -> both().serialize(p)).toList()); }
        @Override public void setPages(List<net.md_5.bungee.api.chat.BaseComponent[]> to) { pages(new ArrayList<>(to.stream().map(p -> both().deserialize(p)).toList())); }
        @Override public void setPages(net.md_5.bungee.api.chat.BaseComponent[]... to) { setPages(List.of(to)); }
        @Override public void addPage(net.md_5.bungee.api.chat.BaseComponent[]... more) { for (net.md_5.bungee.api.chat.BaseComponent[] p : more) addPages(both().deserialize(p)); }
    }

    // ---- Potions ----

    static Map<String, Object> effect(PotionEffect e) {
        Map<String, Object> m = new LinkedHashMap<>();
        m.put("id", e.getType().getKey().toString());
        m.put("amplifier", (byte) e.getAmplifier());
        m.put("duration", e.getDuration());
        m.put("ambient", (byte) (e.isAmbient() ? 1 : 0));
        m.put("show_particles", (byte) (e.hasParticles() ? 1 : 0));
        m.put("show_icon", (byte) (e.hasIcon() ? 1 : 0));
        return m;
    }

    static PotionEffect effect(Object of) {
        Map<String, Object> m = Nbt.map(of);
        NamespacedKey key = NamespacedKey.fromString(String.valueOf(m.get("id")));
        PotionEffectType kind = key == null ? null : org.bukkit.Registry.MOB_EFFECT.get(key);
        if (kind == null) {
            return null;
        }
        boolean shown = Nbt.number(m.get("show_particles"), 1) != 0;
        return new PotionEffect(kind, (int) Nbt.number(m.get("duration"), 1), (int) Nbt.number(m.get("amplifier"), 0) & 0xff, Nbt.number(m.get("ambient"), 0) != 0, shown, Nbt.number(m.get("show_icon"), shown ? 1 : 0) != 0);
    }

    public boolean hasBasePotionType() { return inside("potion_contents").containsKey("potion"); }
    public PotionType getBasePotionType() { NamespacedKey key = hasBasePotionType() ? NamespacedKey.fromString(String.valueOf(inside("potion_contents").get("potion"))) : null; return key == null ? null : org.bukkit.Registry.POTION.get(key); }
    public void setBasePotionType(PotionType to) { inside("potion_contents", "potion", to == null ? null : to.getKey().toString()); }
    public List<PotionEffect> getCustomEffects() { List<PotionEffect> out = new ArrayList<>(); for (Object e : list(inside("potion_contents").get("custom_effects"))) { PotionEffect one = effect(e); if (one != null) out.add(one); } return out; }
    public List<PotionEffect> getAllEffects() { return getCustomEffects(); }
    public boolean hasCustomEffects() { return !getCustomEffects().isEmpty(); }
    public boolean hasCustomEffect(PotionEffectType kind) { return getCustomEffects().stream().anyMatch(e -> e.getType().equals(kind)); }
    private void effects(List<PotionEffect> to) { inside("potion_contents", "custom_effects", to.isEmpty() ? null : new ArrayList<Object>(to.stream().map(Meta::effect).toList())); }
    public boolean addCustomEffect(PotionEffect e, boolean replace) { List<PotionEffect> all = getCustomEffects(); boolean had = all.stream().anyMatch(o -> o.getType().equals(e.getType())); if (had && !replace) return false; all.removeIf(o -> o.getType().equals(e.getType())); all.add(e); effects(all); return true; }
    public boolean removeCustomEffect(PotionEffectType kind) { List<PotionEffect> all = getCustomEffects(); boolean had = all.removeIf(o -> o.getType().equals(kind)); effects(all); return had; }
    public boolean clearCustomEffects() { boolean had = hasCustomEffects(); effects(List.of()); return had; }
    private boolean colours() { return type.name().startsWith("LEATHER_") || type == Material.WOLF_ARMOR; }
    public boolean hasColor() { return colours() ? has("dyed_color") : inside("potion_contents").containsKey("custom_color"); }
    public boolean isDyed() { return has("dyed_color"); }
    public Color getColor() {
        if (colours()) {
            return isDyed() ? Color.fromRGB(number("dyed_color", 0) & 0xffffff) : Color.fromRGB(0xA06540);
        }
        return hasColor() ? Color.fromRGB((int) Nbt.number(inside("potion_contents").get("custom_color"), 0) & 0xffffff) : null;
    }
    public void setColor(Color to) { if (colours()) part("dyed_color", to == null ? null : to.asRGB()); else inside("potion_contents", "custom_color", to == null ? null : to.asRGB()); }
    public boolean hasCustomPotionName() { return inside("potion_contents").containsKey("custom_name"); }
    public String getCustomPotionName() { Object n = inside("potion_contents").get("custom_name"); return n == null ? null : String.valueOf(n); }
    public void setCustomPotionName(String to) { inside("potion_contents", "custom_name", to); }

    // ---- Armor trims ----

    public boolean hasTrim() { return has("trim"); }
    public org.bukkit.inventory.meta.trim.ArmorTrim getTrim() {
        if (!hasTrim()) return null;
        var material = org.bukkit.Registry.TRIM_MATERIAL.get(NamespacedKey.fromString(String.valueOf(inside("trim").get("material"))));
        var pattern = org.bukkit.Registry.TRIM_PATTERN.get(NamespacedKey.fromString(String.valueOf(inside("trim").get("pattern"))));
        return material == null || pattern == null ? null : new org.bukkit.inventory.meta.trim.ArmorTrim(material, pattern);
    }
    public void setTrim(org.bukkit.inventory.meta.trim.ArmorTrim to) { part("trim", to == null ? null : new LinkedHashMap<>(Map.of("material", to.getMaterial().getKey().toString(), "pattern", to.getPattern().getKey().toString()))); }

    // ---- Fireworks ----

    private static final String[] SHAPES = {"small_ball", "large_ball", "star", "burst", "creeper"};
    private static final org.bukkit.FireworkEffect.Type[] TYPES = {org.bukkit.FireworkEffect.Type.BALL, org.bukkit.FireworkEffect.Type.BALL_LARGE, org.bukkit.FireworkEffect.Type.STAR, org.bukkit.FireworkEffect.Type.BURST, org.bukkit.FireworkEffect.Type.CREEPER};

    private static Map<String, Object> burst(org.bukkit.FireworkEffect e) {
        Map<String, Object> m = new LinkedHashMap<>();
        m.put("shape", SHAPES[List.of(TYPES).indexOf(e.getType())]);
        m.put("colors", e.getColors().stream().mapToInt(Color::asRGB).toArray());
        m.put("fade_colors", e.getFadeColors().stream().mapToInt(Color::asRGB).toArray());
        m.put("has_trail", (byte) (e.hasTrail() ? 1 : 0));
        m.put("has_twinkle", (byte) (e.hasFlicker() ? 1 : 0));
        return m;
    }

    private static org.bukkit.FireworkEffect burst(Object of) {
        Map<String, Object> m = Nbt.map(of);
        List<Color> colors = list(m.get("colors")).stream().map(v -> Color.fromRGB((int) Nbt.number(v, 0) & 0xffffff)).toList();
        List<Color> fades = list(m.get("fade_colors")).stream().map(v -> Color.fromRGB((int) Nbt.number(v, 0) & 0xffffff)).toList();
        return org.bukkit.FireworkEffect.builder().with(TYPES[Math.max(0, List.of(SHAPES).indexOf(String.valueOf(m.get("shape"))))]).withColor(colors.isEmpty() ? List.of(Color.BLACK) : colors).withFade(fades).trail(Nbt.number(m.get("has_trail"), 0) != 0).flicker(Nbt.number(m.get("has_twinkle"), 0) != 0).build();
    }

    public List<org.bukkit.FireworkEffect> getEffects() { return new ArrayList<>(list(inside("fireworks").get("explosions")).stream().map(Meta::burst).toList()); }
    private void bursts(List<org.bukkit.FireworkEffect> to) { inside("fireworks", "explosions", to.isEmpty() ? null : new ArrayList<Object>(to.stream().map(Meta::burst).toList())); }
    public void addEffect(org.bukkit.FireworkEffect one) { List<org.bukkit.FireworkEffect> all = getEffects(); all.add(one); bursts(all); }
    public void addEffects(org.bukkit.FireworkEffect... more) { for (var one : more) addEffect(one); }
    public void addEffects(Iterable<org.bukkit.FireworkEffect> more) { for (var one : more) addEffect(one); }
    public int getEffectsSize() { return getEffects().size(); }
    public void removeEffect(int n) { List<org.bukkit.FireworkEffect> all = getEffects(); all.remove(n); bursts(all); }
    public void clearEffects() { bursts(List.of()); }
    public boolean hasEffects() { return getEffectsSize() > 0; }
    public boolean hasPower() { return inside("fireworks").containsKey("flight_duration"); }
    public int getPower() { return (int) Nbt.number(inside("fireworks").get("flight_duration"), 0); }
    public void setPower(int to) { inside("fireworks", "flight_duration", (byte) to); }
    public boolean hasEffect() { return has("firework_explosion"); }
    public org.bukkit.FireworkEffect getEffect() { return hasEffect() ? burst(part("firework_explosion")) : null; }
    public void setEffect(org.bukkit.FireworkEffect to) { part("firework_explosion", to == null ? null : burst(to)); }

    // ---- Banners ----

    public List<org.bukkit.block.banner.Pattern> getPatterns() {
        List<org.bukkit.block.banner.Pattern> out = new ArrayList<>();
        for (Object one : list(part("banner_patterns"))) {
            Map<String, Object> m = Nbt.map(one);
            var kind = org.bukkit.Registry.BANNER_PATTERN.get(NamespacedKey.fromString(String.valueOf(m.get("pattern"))));
            if (kind != null) out.add(new org.bukkit.block.banner.Pattern(org.bukkit.DyeColor.valueOf(String.valueOf(m.get("color")).toUpperCase(java.util.Locale.ROOT)), kind));
        }
        return out;
    }
    public void setPatterns(List<org.bukkit.block.banner.Pattern> to) {
        List<Object> out = new ArrayList<>();
        for (var p : to) out.add(new LinkedHashMap<>(Map.of("pattern", org.bukkit.Registry.BANNER_PATTERN.getKey(p.getPattern()).toString(), "color", p.getColor().name().toLowerCase(java.util.Locale.ROOT))));
        part("banner_patterns", out.isEmpty() ? null : out);
    }
    public void addPattern(org.bukkit.block.banner.Pattern one) { var all = getPatterns(); all.add(one); setPatterns(all); }
    public org.bukkit.block.banner.Pattern getPattern(int n) { return getPatterns().get(n); }
    public org.bukkit.block.banner.Pattern removePattern(int n) { var all = getPatterns(); var gone = all.remove(n); setPatterns(all); return gone; }
    public void setPattern(int n, org.bukkit.block.banner.Pattern to) { var all = getPatterns(); all.set(n, to); setPatterns(all); }
    public int numberOfPatterns() { return getPatterns().size(); }

    // ---- Things that hold things ----

    private List<ItemStack> stacks(String name) { List<ItemStack> out = new ArrayList<>(); for (Object one : list(part(name))) { ItemStack s = Items.api(Items.read(one)); if (s != null) out.add(s); } return out; }
    private void stacks(String name, List<ItemStack> to) { List<Object> out = new ArrayList<>(); if (to != null) for (ItemStack s : to) if (!Slots.nothing(s)) out.add(Nbt.read(Items.of(s).text())); part(name, out.isEmpty() ? null : out); }
    public boolean hasItems() { return !getItems().isEmpty(); }
    public List<ItemStack> getItems() { return stacks("bundle_contents"); }
    public void setItems(List<ItemStack> to) { stacks("bundle_contents", to); }
    public void addItem(ItemStack one) { var all = getItems(); all.add(one); setItems(all); }
    public boolean hasChargedProjectiles() { return !getChargedProjectiles().isEmpty(); }
    public List<ItemStack> getChargedProjectiles() { return stacks("charged_projectiles"); }
    public void setChargedProjectiles(List<ItemStack> to) { stacks("charged_projectiles", to); }
    public void addChargedProjectile(ItemStack one) { var all = getChargedProjectiles(); all.add(one); setChargedProjectiles(all); }

    // ---- Compasses and maps ----

    public boolean hasLodestone() { return inside("lodestone_tracker").containsKey("target"); }
    public boolean isLodestoneCompass() { return has("lodestone_tracker"); }
    public boolean isLodestoneTracked() { return Nbt.number(inside("lodestone_tracker").get("tracked"), 1) != 0; }
    public void setLodestoneTracked(boolean to) { inside("lodestone_tracker", "tracked", (byte) (to ? 1 : 0)); }
    public void clearLodestone() { part("lodestone_tracker", null); }
    public org.bukkit.Location getLodestone() {
        Map<String, Object> at = Nbt.map(inside("lodestone_tracker").get("target"));
        List<Object> pos = list(at.get("pos"));
        if (pos.size() < 3) return null;
        NamespacedKey dim = NamespacedKey.fromString(String.valueOf(at.get("dimension")));
        return new org.bukkit.Location(Host.server.getWorld(dim), Nbt.number(pos.get(0), 0), Nbt.number(pos.get(1), 0), Nbt.number(pos.get(2), 0));
    }
    public void setLodestone(org.bukkit.Location to) { inside("lodestone_tracker", "target", to == null ? null : new LinkedHashMap<>(Map.of("dimension", to.getWorld().getKey().toString(), "pos", new int[] {to.getBlockX(), to.getBlockY(), to.getBlockZ()}))); }
    public boolean hasMapId() { return has("map_id"); }
    public int getMapId() { return number("map_id", 0); }
    public void setMapId(int to) { part("map_id", to); }

    // ---- What a block has when it is put down ----

    public boolean hasBlockData() { return has("block_state"); }
    public org.bukkit.block.data.BlockData getBlockData(Material of) {
        StringBuilder out = new StringBuilder();
        inside("block_state").forEach((k, v) -> out.append(out.length() > 0 ? "," : "").append(k).append('=').append(v));
        return Host.server.createBlockData(of, out.length() == 0 ? null : "[" + out + "]");
    }
    public void setBlockData(org.bukkit.block.data.BlockData to) {
        String text = to.getAsString();
        Map<String, Object> m = new LinkedHashMap<>();
        int cut = text.indexOf('[');
        if (cut >= 0) for (String pair : text.substring(cut + 1, text.length() - 1).split(",")) m.put(pair.substring(0, pair.indexOf('=')), pair.substring(pair.indexOf('=') + 1));
        part("block_state", m.isEmpty() ? null : m);
    }
    public boolean hasBlockState() { return has("container") || has("block_entity_data"); }
    public void clearBlockState() { part("container", null); part("block_entity_data", null); }
    public org.bukkit.block.BlockState getBlockState() { return Snapshot.onItem(this); }
    public void setBlockState(org.bukkit.block.BlockState to) { if (Stub.behind(to) instanceof Snapshot s) s.onto(this); }

    /** What a container's item holds, by slot. */
    Map<Integer, Items.Stack> contents() { Map<Integer, Items.Stack> out = new java.util.TreeMap<>(); for (Object one : list(part("container"))) { Items.Stack s = Items.read(Nbt.map(one).get("item")); if (s != null) out.put((int) Nbt.number(Nbt.map(one).get("slot"), 0), s); } return out; }
    void contents(Map<Integer, Items.Stack> to) { List<Object> out = new ArrayList<>(); to.forEach((slot, s) -> out.add(new LinkedHashMap<>(Map.of("slot", slot, "item", Nbt.read(s.text()))))); part("container", out.isEmpty() ? null : out); }

    public ItemMeta clone() { return new Meta(type, Nbt.map(Nbt.copy(parts))).api; }
    @Override public boolean equals(Object other) { return Stub.behind(other) instanceof Meta m && Items.same(m.parts, parts); }
    @Override public int hashCode() { return parts.keySet().hashCode(); }
    @Override public String toString() { return "ItemMeta" + getAsComponentString(); }
}
