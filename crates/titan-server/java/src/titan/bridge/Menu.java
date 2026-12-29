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
    final Inventory api = Stub.of(Inventory.class, this);

    Menu(InventoryHolder holder, InventoryType type, int size, Component title) {
        this.holder = holder;
        this.type = type;
        this.size = size;
        this.title = title;
        this.items = new Items.Stack[size];
    }

    private void push(int slot) {
        if (OPEN.containsKey(id)) {
            Host.backend.menuSet(id, slot, items[slot] == null ? "" : items[slot].text(), items[slot] == null ? 0 : items[slot].amount, "");
        }
    }

    /** The server takes its copy, for the first of those who look. */
    void show() {
        if (OPEN.putIfAbsent(id, this) == null) {
            Host.backend.menuMake(id, size);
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
        int size = other.getSize() == 5 ? 5 : Math.min(54, (other.getSize() + 8) / 9 * 9);
        Menu out = new Menu(api.getHolder(), other.getType(), size, other.getType().defaultTitle());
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

    public int close() { int n = viewers.size(); for (TitanPlayer one : new ArrayList<>(viewers)) one.closeInventory(); return n; }
    public List<HumanEntity> getViewers() { List<HumanEntity> out = new ArrayList<>(); viewers.forEach(v -> out.add(v.api)); return out; }
    public InventoryType getType() { return type; }
    public InventoryHolder getHolder() { return holder; }
    public InventoryHolder getHolder(boolean snapshot) { return holder; }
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
