package titan.bridge;

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.ListIterator;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicLong;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.TextDecoration;
import net.kyori.adventure.text.serializer.gson.GsonComponentSerializer;
import org.bukkit.Material;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.InventoryView;
import org.bukkit.inventory.ItemStack;

/**
 * An inventory a plugin made to show players: a menu of buttons, a shop, a kit. The plugin
 * holds what is in it; while somebody has it open the server holds a copy, which is what
 * the player's game is shown and what their clicks change.
 */
public final class Menu {
    private static final AtomicLong NEXT = new AtomicLong(1);
    /** The menus somebody has open, by number. */
    static final Map<Long, Menu> OPEN = new ConcurrentHashMap<>();

    final long id = NEXT.getAndIncrement();
    final int size;
    final InventoryType type;
    final InventoryHolder holder;
    Component title;
    final ItemStack[] items;
    final List<TitanPlayer> viewers = new ArrayList<>();
    final Inventory api = Stub.of(Inventory.class, this);

    Menu(InventoryHolder holder, InventoryType type, int size, Component title) {
        this.holder = holder;
        this.type = type;
        this.size = size;
        this.title = title;
        this.items = new ItemStack[size];
    }

    /** A stack's name, lore and glint as the game keeps them on an item, in JSON ("" for none). */
    static String components(ItemStack stack) {
        Items.Meta meta = Items.of(stack) == null ? null : Items.of(stack).meta;
        if (meta == null || (meta.name == null && meta.lore == null && !meta.glint)) {
            return "";
        }
        StringBuilder out = new StringBuilder("{");
        if (meta.name != null) {
            out.append("\"custom_name\":").append(plain(meta.name));
        }
        if (meta.lore != null) {
            out.append(out.length() > 1 ? "," : "").append("\"lore\":[");
            for (int i = 0; i < meta.lore.size(); i++) {
                out.append(i > 0 ? "," : "").append(plain(meta.lore.get(i)));
            }
            out.append("]");
        }
        if (meta.glint) {
            out.append(out.length() > 1 ? "," : "").append("\"enchantment_glint_override\":true");
        }
        return out.append("}").toString();
    }

    /** (A name or a line a plugin wrote stands upright unless it says otherwise, as on Paper.) */
    private static String plain(Component text) {
        return GsonComponentSerializer.gson().serialize(text.decorationIfAbsent(TextDecoration.ITALIC, TextDecoration.State.FALSE));
    }

    private static boolean nothing(ItemStack stack) {
        return stack == null || stack.getType() == Material.AIR || stack.getAmount() <= 0;
    }

    private void push(int slot) {
        if (OPEN.containsKey(id)) {
            ItemStack stack = items[slot];
            Host.backend.menuSet(id, slot, nothing(stack) ? "" : stack.getType().getKey().toString(), nothing(stack) ? 0 : stack.getAmount(), nothing(stack) ? "" : components(stack));
        }
    }

    /** The server takes its copy, for the first of those who look. */
    void show() {
        if (OPEN.putIfAbsent(id, this) == null) {
            Host.backend.menuMake(id, size);
            for (int i = 0; i < size; i++) {
                if (!nothing(items[i])) {
                    push(i);
                }
            }
        }
    }

    /** Nobody looks any more: the server lets go of its copy. */
    void hide() {
        if (viewers.isEmpty() && OPEN.remove(id) != null) {
            Host.backend.menuDrop(id);
        }
    }

    /** A player's clicks changed a slot: the plugin's own stack follows (keeping its name if it is the same thing). */
    void changed(int slot, String item, int count) {
        if (slot < 0 || slot >= size) {
            return;
        }
        Material now = count <= 0 || item.isEmpty() ? null : Material.matchMaterial(item);
        if (now == null) {
            items[slot] = null;
        } else if (items[slot] != null && items[slot].getType() == now) {
            items[slot].setAmount(count);
        } else {
            items[slot] = Items.stack(now, count);
        }
    }

    public int getSize() { return size; }
    public int getMaxStackSize() { return 64; }
    public void setMaxStackSize(int to) { }
    public ItemStack getItem(int slot) { return slot < 0 || slot >= size ? null : items[slot]; }

    public void setItem(int slot, ItemStack stack) {
        if (slot < 0 || slot >= size) {
            return;
        }
        items[slot] = nothing(stack) ? null : stack.clone();
        push(slot);
    }

    public HashMap<Integer, ItemStack> addItem(ItemStack... stacks) {
        HashMap<Integer, ItemStack> left = new HashMap<>();
        for (int n = 0; n < stacks.length; n++) {
            if (nothing(stacks[n])) {
                continue;
            }
            int slot = firstEmpty();
            if (slot < 0) {
                left.put(n, stacks[n]);
            } else {
                setItem(slot, stacks[n]);
            }
        }
        return left;
    }

    public HashMap<Integer, ItemStack> removeItem(ItemStack... stacks) {
        for (ItemStack gone : stacks) {
            for (int i = 0; i < size && gone != null; i++) {
                if (items[i] != null && items[i].isSimilar(gone)) {
                    setItem(i, null);
                    break;
                }
            }
        }
        return new HashMap<>();
    }

    public ItemStack[] getContents() { return items.clone(); }
    public ItemStack[] getStorageContents() { return items.clone(); }
    public void setContents(ItemStack[] to) { for (int i = 0; i < size; i++) setItem(i, i < to.length ? to[i] : null); }
    public void setStorageContents(ItemStack[] to) { setContents(to); }
    public boolean contains(Material what) { return first(what) >= 0; }
    public boolean contains(ItemStack what) { return first(what) >= 0; }
    public int first(Material what) { for (int i = 0; i < size; i++) if (items[i] != null && items[i].getType() == what) return i; return -1; }
    public int first(ItemStack what) { for (int i = 0; i < size; i++) if (items[i] != null && items[i].equals(what)) return i; return -1; }
    public int firstEmpty() { for (int i = 0; i < size; i++) if (nothing(items[i])) return i; return -1; }
    public boolean isEmpty() { for (ItemStack one : items) if (!nothing(one)) return false; return true; }
    public void remove(Material what) { for (int i = 0; i < size; i++) if (items[i] != null && items[i].getType() == what) setItem(i, null); }
    public void remove(ItemStack what) { for (int i = 0; i < size; i++) if (items[i] != null && items[i].equals(what)) setItem(i, null); }
    public void clear(int slot) { setItem(slot, null); }
    public void clear() { for (int i = 0; i < size; i++) setItem(i, null); }
    public int close() { int n = viewers.size(); for (TitanPlayer one : new ArrayList<>(viewers)) one.closeInventory(); return n; }
    public List<HumanEntity> getViewers() { List<HumanEntity> out = new ArrayList<>(); viewers.forEach(v -> out.add(v.api)); return out; }
    public InventoryType getType() { return type; }
    public InventoryHolder getHolder() { return holder; }
    public InventoryHolder getHolder(boolean snapshot) { return holder; }
    public org.bukkit.Location getLocation() { return null; }
    public ListIterator<ItemStack> iterator() { return java.util.Arrays.asList(items).listIterator(); }
    public ListIterator<ItemStack> iterator(int from) { return java.util.Arrays.asList(items).listIterator(Math.max(0, from)); }
    @Override public boolean equals(Object other) { return other == this; }
    @Override public int hashCode() { return Long.hashCode(id); }

    /** One player looking at a menu: the menu above, their own things below. */
    public static final class View {
        final Menu menu;
        final TitanPlayer player;
        final InventoryView api = Stub.of(InventoryView.class, this);

        View(Menu menu, TitanPlayer player) {
            this.menu = menu;
            this.player = player;
        }

        public Inventory getTopInventory() { return menu.api; }
        public Inventory getBottomInventory() { return player.inventory.api; }
        public HumanEntity getPlayer() { return player.api; }
        public InventoryType getType() { return menu.type; }
        public int countSlots() { return menu.size + 36; }
        public Inventory getInventory(int raw) { return raw < 0 ? null : raw < menu.size ? menu.api : player.inventory.api; }

        /** Slots are counted through the menu first, then the player's own: three rows, and the hotbar last. */
        public int convertSlot(int raw) {
            if (raw < menu.size) {
                return raw;
            }
            int below = raw - menu.size;
            return below < 27 ? below + 9 : below - 27;
        }

        public InventoryType.SlotType getSlotType(int raw) { return raw < 0 ? InventoryType.SlotType.OUTSIDE : raw >= menu.size + 27 ? InventoryType.SlotType.QUICKBAR : InventoryType.SlotType.CONTAINER; }
        public ItemStack getItem(int raw) { return raw < 0 ? null : raw < menu.size ? menu.getItem(raw) : player.inventory.getItem(convertSlot(raw)); }
        public void setItem(int raw, ItemStack stack) { if (raw >= 0 && raw < menu.size) menu.setItem(raw, stack); else if (raw >= menu.size) player.inventory.setItem(convertSlot(raw), stack); }
        public ItemStack getCursor() { return Items.stack(Material.AIR, 0); }
        public void setCursor(ItemStack stack) { }
        public void close() { player.closeInventory(); }
        public Component title() { return menu.title; }
        public String getTitle() { return TitanPlayer.plain(menu.title); }
        public String getOriginalTitle() { return getTitle(); }
        public void setTitle(String to) { }
    }
}
