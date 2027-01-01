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
public final class Menu extends Slots {
    @Override public ItemStack getItem(int slot) { return super.getItem(slot); }
    @Override public void setItem(int slot, ItemStack to) { super.setItem(slot, to); }
    @Override public boolean contains(ItemStack what) { return super.contains(what); }
    @Override public boolean contains(ItemStack what, int stacks) { return super.contains(what, stacks); }
    @Override public boolean containsAtLeast(ItemStack what, int atLeast) { return super.containsAtLeast(what, atLeast); }
    @Override public HashMap<Integer, ItemStack> all(ItemStack what) { return super.all(what); }
    @Override public int first(ItemStack what) { return super.first(what); }
    @Override public void remove(ItemStack what) { super.remove(what); }
    @Override public void clear(int slot) { super.clear(slot); }
    @Override public ListIterator<ItemStack> iterator(int from) { return super.iterator(from); }
    private static final AtomicLong NEXT = new AtomicLong(1);
    /** The menus somebody has open, by number. */
    static final Map<Long, Menu> OPEN = new ConcurrentHashMap<>();

    final long id = NEXT.getAndIncrement();
    final int size;
    final InventoryType type;
    final InventoryHolder holder;
    Component title;
    final Items.Stack[] items;
    final List<TitanPlayer> viewers = new ArrayList<>();
    /** How many slots its window has (whole rows of nine, for a chest's), and which of the game's it is. */
    final int wide, screen;
    final Inventory api;

    Menu(InventoryHolder holder, InventoryType type, int size, Component title) {
        this.holder = holder;
        this.type = type;
        this.size = size;
        this.title = title;
        this.items = new Items.Stack[size];
        // (One of the size its kind is shows as that kind does; any other as a chest.)
        int known = type == InventoryType.JUKEBOX ? 8 : size != type.getDefaultSize() ? -1 : switch (type) {
            case DISPENSER, DROPPER -> 6;
            case CRAFTER -> 7;
            case ANVIL -> 9;
            case BEACON -> 10;
            case BLAST_FURNACE -> 11;
            case BREWING -> 12;
            case WORKBENCH -> 13;
            case ENCHANTING -> 14;
            case FURNACE -> 15;
            case GRINDSTONE -> 16;
            case HOPPER -> 17;
            case LECTERN -> 18;
            case LOOM -> 19;
            case SHULKER_BOX -> 21;
            case SMITHING, SMITHING_NEW -> 22;
            case SMOKER -> 23;
            case CARTOGRAPHY -> 24;
            case STONECUTTER -> 25;
            default -> -1;
        };
        this.wide = known == 8 ? 27 : known >= 0 ? size : Math.clamp((size + 8) / 9 * 9, 9, 54);
        this.screen = known >= 0 ? known : wide / 9 - 1;
        this.api = Stub.of(kind(type, holder), this);
    }

    /** What the API has one of this kind be, so long as whoever holds it is who that kind has hold it. */
    private static Class<? extends Inventory> kind(InventoryType type, InventoryHolder holder) {
        Class<? extends Inventory> kind = Slots.Held.kind(type);
        try {
            return holder == null || kind.getMethod("getHolder").getReturnType().isInstance(holder) ? kind : Inventory.class;
        } catch (NoSuchMethodException e) {
            return Inventory.class;
        }
    }

    private void push(int slot) {
        if (OPEN.containsKey(id)) {
            Host.backend.menuSet(id, slot, items[slot] == null ? "" : items[slot].text(), items[slot] == null ? 0 : items[slot].amount, "");
        }
    }

    /** The server takes its copy, for the first of those who look. */
    void show() {
        if (OPEN.putIfAbsent(id, this) == null) {
            Host.backend.menuMake(id, wide);
            for (int i = 0; i < size; i++) {
                if (items[i] != null) {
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

    /** A player's clicks changed a slot: the plugin's own follows. */
    void changed(int slot, String item) {
        if (slot >= 0 && slot < size) {
            items[slot] = item.isEmpty() ? null : Items.read(item);
            if (mirror != null && slot < mirror.getSize()) {
                mirror.write(slot, items[slot]);
            }
        }
    }

    /** A window on something else's inventory (a chest, a player's things): one for each such, while it is looked into. */
    static Menu onto(Slots other, Inventory api) {
        for (Menu open : OPEN.values()) {
            if (open.mirror != null && open.mirror.equals(other)) {
                return open;
            }
        }
        Menu out = new Menu(api.getHolder(), other.getType(), Math.min(54, other.getSize()), other.getType().defaultTitle());
        out.mirror = other;
        out.follow();
        return out;
    }

    /** What changed in the other inventory since is changed here. */
    private void follow() {
        Items.Stack[] now = mirror.readAll();
        for (int i = 0; i < now.length && i < size; i++) {
            if (now[i] == null ? items[i] != null : items[i] == null || !now[i].text().equals(items[i].text())) {
                items[i] = now[i];
                push(i);
            }
        }
    }

    static void tick() {
        if (!OPEN.isEmpty()) {
            for (Menu one : OPEN.values()) {
                if (one.mirror != null) {
                    one.follow();
                }
            }
        }
        Windows.check();
    }

    /** What this shows, for one that is only a window on a chest or the like. */
    Slots mirror;

    @Override public int getSize() { return size; }
    @Override Items.Stack read(int slot) { return items[slot]; }
    @Override Items.Stack[] readAll() { return items.clone(); }

    @Override void write(int slot, Items.Stack stack) {
        items[slot] = stack;
        push(slot);
        if (mirror != null) {
            mirror.write(slot, stack);
        }
    }

    private int most = 99;
    @Override public int getMaxStackSize() { return most; }
    @Override public void setMaxStackSize(int to) { most = to; }

    /** Renames the menu, and the window of every player looking at it. */
    public void setTitle(String to) {
        title = net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer.legacySection().deserialize(to);
        for (TitanPlayer one : viewers) {
            if (one.view != null && one.view.menu == this) {
                one.view.called = title;
                if (one.view.shown()) {
                    Host.backend.ask("window_title", one.name, GsonComponentSerializer.gson().serialize(title));
                }
            }
        }
    }

    public int close() { int n = viewers.size(); for (TitanPlayer one : new ArrayList<>(viewers)) one.closeInventory(); return n; }
    public List<HumanEntity> getViewers() { List<HumanEntity> out = new ArrayList<>(); viewers.forEach(v -> out.add(v.api)); return out; }
    public InventoryType getType() { return type; }
    public InventoryHolder getHolder() { return holder; }
    public InventoryHolder getHolder(boolean snapshot) { return holder; }
    @Override public boolean equals(Object other) { return other == this; }
    @Override public int hashCode() { return Long.hashCode(id); }

    /** One player looking at a menu: the menu above, their own things below. */
    public static final class View extends Windows.Sight {
        final Menu menu;

        View(Menu menu, TitanPlayer player) {
            super(player);
            this.menu = menu;
            this.api = Windows.stand(this);
        }

        @Override int size() { return menu.wide; }
        @Override public Inventory getTopInventory() { return menu.api; }
        @Override public Inventory getBottomInventory() { return super.getBottomInventory(); }
        @Override public HumanEntity getPlayer() { return super.getPlayer(); }
        @Override public InventoryType getType() { return menu.type; }
        @Override Component usual() { return menu.title; }
        @Override public void setTitle(String to) { menu.setTitle(to); }
        @Override long token() { return -menu.id; }
        @Override boolean shown() { return player.view == this; }
        @Override public org.bukkit.inventory.MenuType getMenuType() { return org.bukkit.Registry.MENU.get(org.bukkit.NamespacedKey.minecraft(Windows.MenuKind.ALL.get(menu.screen))); }

        // The view's own slots, cursor and slot kinds, as InventoryView asks for them.
        @Override public ItemStack getItem(int raw) { return super.getItem(raw); }
        @Override public void setItem(int raw, ItemStack to) { super.setItem(raw, to); }
        @Override public ItemStack getCursor() { return super.getCursor(); }
        @Override public void setCursor(ItemStack to) { super.setCursor(to); }
        @Override public Inventory getInventory(int raw) { return super.getInventory(raw); }
        @Override public int convertSlot(int raw) { return super.convertSlot(raw); }
        @Override public int countSlots() { return super.countSlots(); }
        @Override public org.bukkit.event.inventory.InventoryType.SlotType getSlotType(int raw) { return super.getSlotType(raw); }
        @Override public boolean isInTop(int raw) { return super.isInTop(raw); }
        @Override public boolean setProperty(InventoryView.Property what, int to) { return super.setProperty(what, to); }
    }
}
