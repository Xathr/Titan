package titan.bridge;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.Iterator;
import java.util.List;
import java.util.ListIterator;
import org.bukkit.Location;
import org.bukkit.Material;
import org.bukkit.entity.HumanEntity;
import org.bukkit.event.inventory.InventoryType;
import org.bukkit.inventory.BlastingRecipe;
import org.bukkit.inventory.CookingRecipe;
import org.bukkit.inventory.FurnaceRecipe;
import org.bukkit.inventory.Inventory;
import org.bukkit.inventory.InventoryHolder;
import org.bukkit.inventory.ItemStack;
import org.bukkit.inventory.Recipe;
import org.bukkit.inventory.RecipeChoice;
import org.bukkit.inventory.SmokingRecipe;

/**
 * Everything an inventory can be asked, worked out from what is in each slot. A stack a plugin
 * takes from here is the one in the slot: what it changes of it is changed there.
 */
public abstract class Slots {
    /** What is in a slot, afresh; null for nothing. */
    abstract Items.Stack read(int slot);

    /** Puts something in a slot; null for nothing. */
    abstract void write(int slot, Items.Stack stack);

    public abstract int getSize();

    /** How many slots, from the first, things may be put away in. */
    int store() { return getSize(); }

    /** All of it at once, for those that can be read at once for less. */
    Items.Stack[] readAll() {
        Items.Stack[] out = new Items.Stack[getSize()];
        for (int i = 0; i < out.length; i++) {
            out[i] = read(i);
        }
        return out;
    }

    private ItemStack held(int slot, Items.Stack stack) {
        if (stack == null || stack.isEmpty()) {
            return null;
        }
        return stack.livesIn(this, slot).api();
    }

    /** A stack from here was changed by whoever took it: so is the slot, if it still holds that. */
    final void changed(int slot, Material was, Items.Stack to) {
        Items.Stack now = read(slot);
        if (now == to || now != null && now.type == was) {
            write(slot, to.isEmpty() ? null : to);
        }
    }

    static boolean nothing(ItemStack stack) { return stack == null || stack.getType() == Material.AIR || stack.getAmount() <= 0; }

    public int getMaxStackSize() { return 99; }
    public void setMaxStackSize(int to) { }
    public ItemStack getItem(int slot) { return slot < 0 || slot >= getSize() ? null : held(slot, read(slot)); }

    public void setItem(int slot, ItemStack stack) {
        if (slot >= 0 && slot < getSize()) {
            write(slot, nothing(stack) ? null : Items.of(stack).copy());
        }
    }

    private int most(Items.Stack stack) { return Math.min(getMaxStackSize(), stack.getMaxStackSize()); }

    public HashMap<Integer, ItemStack> addItem(ItemStack... stacks) {
        HashMap<Integer, ItemStack> left = new HashMap<>();
        Items.Stack[] all = readAll();
        for (int n = 0; n < stacks.length; n++) {
            if (nothing(stacks[n])) {
                continue;
            }
            Items.Stack put = Items.of(stacks[n]).copy();
            int most = most(put);
            // (On top of the same first, then in empty slots.)
            for (int pass = 0; pass < 2 && put.amount > 0; pass++) {
                for (int i = 0; i < store() && put.amount > 0; i++) {
                    Items.Stack there = all[i];
                    boolean empty = there == null || there.isEmpty();
                    if (pass == 0 ? empty || there.amount >= most || !there.alike(put) : !empty) {
                        continue;
                    }
                    int more = Math.min(put.amount, most - (empty ? 0 : there.amount));
                    Items.Stack now = put.copy();
                    now.amount = more + (empty ? 0 : there.amount);
                    all[i] = now;
                    write(i, now);
                    put.amount -= more;
                }
            }
            if (put.amount > 0) {
                left.put(n, put.api());
            }
        }
        return left;
    }

    private HashMap<Integer, ItemStack> take(int slots, ItemStack... stacks) {
        HashMap<Integer, ItemStack> left = new HashMap<>();
        Items.Stack[] all = readAll();
        for (int n = 0; n < stacks.length; n++) {
            if (nothing(stacks[n])) {
                continue;
            }
            Items.Stack gone = Items.of(stacks[n]).copy();
            for (int i = 0; i < slots && gone.amount > 0; i++) {
                Items.Stack there = all[i];
                if (there == null || !there.alike(gone)) {
                    continue;
                }
                int less = Math.min(gone.amount, there.amount);
                gone.amount -= less;
                Items.Stack now = there.copy();
                now.amount = there.amount - less;
                all[i] = now.amount > 0 ? now : null;
                write(i, all[i]);
            }
            if (gone.amount > 0) {
                left.put(n, gone.api());
            }
        }
        return left;
    }

    public HashMap<Integer, ItemStack> removeItem(ItemStack... stacks) { return take(store(), stacks); }
    public HashMap<Integer, ItemStack> removeItemAnySlot(ItemStack... stacks) { return take(getSize(), stacks); }

    private ItemStack[] some(int from, int to) {
        Items.Stack[] all = readAll();
        ItemStack[] out = new ItemStack[to - from];
        for (int i = from; i < to; i++) {
            out[i - from] = held(i, all[i]);
        }
        return out;
    }

    final void put(int from, int to, ItemStack[] stacks) {
        for (int i = from; i < to; i++) {
            setItem(i, stacks != null && i - from < stacks.length ? stacks[i - from] : null);
        }
    }

    final ItemStack[] part(int from, int to) { return some(from, to); }

    public ItemStack[] getContents() { return some(0, getSize()); }
    public ItemStack[] getStorageContents() { return some(0, store()); }
    public void setContents(ItemStack[] to) { put(0, getSize(), to); }
    public void setStorageContents(ItemStack[] to) { put(0, store(), to); }

    private int count(Material what) { int n = 0; for (Items.Stack s : readAll()) if (s != null && s.type == what) n += s.amount; return n; }
    public boolean contains(Material what) { return first(what) >= 0; }
    public boolean contains(ItemStack what) { return first(what) >= 0; }
    public boolean contains(Material what, int atLeast) { return atLeast <= 0 || count(what) >= atLeast; }

    public boolean contains(ItemStack what, int stacks) {
        if (what == null) return false;
        for (ItemStack s : getContents()) if (s != null && s.equals(what)) stacks--;
        return stacks <= 0;
    }

    public boolean containsAtLeast(ItemStack what, int atLeast) {
        Items.Stack like = Items.of(what);
        if (like == null) {
            return false;
        }
        for (Items.Stack s : readAll()) if (s != null && s.alike(like)) atLeast -= s.amount;
        return atLeast <= 0;
    }

    public HashMap<Integer, ItemStack> all(Material what) { HashMap<Integer, ItemStack> out = new HashMap<>(); ItemStack[] all = getContents(); for (int i = 0; i < all.length; i++) if (all[i] != null && all[i].getType() == what) out.put(i, all[i]); return out; }
    public HashMap<Integer, ItemStack> all(ItemStack what) { HashMap<Integer, ItemStack> out = new HashMap<>(); ItemStack[] all = getContents(); for (int i = 0; i < all.length; i++) if (all[i] != null && all[i].equals(what)) out.put(i, all[i]); return out; }
    public int first(Material what) { Items.Stack[] all = readAll(); for (int i = 0; i < all.length; i++) if (all[i] != null && all[i].type == what) return i; return -1; }
    public int first(ItemStack what) { Items.Stack like = Items.of(what); Items.Stack[] all = readAll(); for (int i = 0; i < all.length && like != null; i++) if (all[i] != null && all[i].amount == like.amount && all[i].alike(like)) return i; return -1; }
    public int firstEmpty() { Items.Stack[] all = readAll(); for (int i = 0; i < store(); i++) if (all[i] == null || all[i].isEmpty()) return i; return -1; }
    public boolean isEmpty() { for (Items.Stack s : readAll()) if (s != null && !s.isEmpty()) return false; return true; }
    public void remove(Material what) { Items.Stack[] all = readAll(); for (int i = 0; i < all.length; i++) if (all[i] != null && all[i].type == what) write(i, null); }
    public void remove(ItemStack what) { for (int i : all(what).keySet()) write(i, null); }
    public void clear(int slot) { if (slot >= 0 && slot < getSize()) write(slot, null); }
    public void clear() { for (int i = 0; i < getSize(); i++) write(i, null); }

    public int close() { return 0; }
    public List<HumanEntity> getViewers() { return new ArrayList<>(); }
    public InventoryType getType() { return InventoryType.CHEST; }
    public InventoryHolder getHolder() { return null; }
    public InventoryHolder getHolder(boolean snapshot) { return getHolder(); }
    public Location getLocation() { return null; }
    public ListIterator<ItemStack> iterator() { return Arrays.asList(getContents()).listIterator(); }
    public ListIterator<ItemStack> iterator(int from) { return Arrays.asList(getContents()).listIterator(Math.max(0, from)); }

    // A furnace's three slots, and a brewing stand's five, by name.
    private boolean brews() { return getType() == InventoryType.BREWING; }
    public boolean isFuel(ItemStack stack) { Items.Stack like = Items.of(stack); return like != null && !like.isEmpty() && Items.facts(like.type)[3] > 0; }
    public ItemStack getSmelting() { return getItem(0); }
    public void setSmelting(ItemStack to) { setItem(0, to); }
    public ItemStack getFuel() { return getItem(brews() ? 4 : 1); }
    public void setFuel(ItemStack to) { setItem(brews() ? 4 : 1, to); }
    public ItemStack getResult() { return getItem(2); }
    public void setResult(ItemStack to) { setItem(2, to); }
    public ItemStack getIngredient() { return getItem(3); }
    public void setIngredient(ItemStack to) { setItem(3, to); }
    // And the one thing in a jukebox, a pot or on a lectern.
    public ItemStack getRecord() { return getItem(0); }
    public void setRecord(ItemStack to) { setItem(0, to); }
    public ItemStack getItem() { return getItem(0); }
    public void setItem(ItemStack to) { setItem(0, to); }
    public ItemStack getBook() { return getItem(0); }
    public void setBook(ItemStack to) { setItem(0, to); }

    /** Whether this kind of furnace has a cooking recipe that takes the given item. */
    public boolean canSmelt(ItemStack what) {
        if (nothing(what)) {
            return false;
        }
        InventoryType kind = getType();
        for (Iterator<Recipe> it = Recipes.all(); it.hasNext();) {
            Recipe recipe = it.next();
            if (!(recipe instanceof CookingRecipe<?> cooking)) {
                continue;
            }
            boolean fits = kind == InventoryType.BLAST_FURNACE ? recipe instanceof BlastingRecipe
                : kind == InventoryType.SMOKER ? recipe instanceof SmokingRecipe
                : recipe instanceof FurnaceRecipe;
            if (!fits) {
                continue;
            }
            RecipeChoice input = cooking.getInputChoice();
            if (input != null ? input.test(what) : cooking.getInput().getType() == what.getType()) {
                return true;
            }
        }
        return false;
    }

    // An anvil's two inputs and the cost of using it.
    public ItemStack getFirstItem() { return getItem(0); }
    public void setFirstItem(ItemStack to) { setItem(0, to); }
    public ItemStack getSecondItem() { return getItem(1); }
    public void setSecondItem(ItemStack to) { setItem(1, to); }
    private int repair, material;
    private boolean beyond;
    public int getRepairCost() { return repair; }
    public void setRepairCost(int to) { repair = Math.max(0, to); }
    public int getRepairCostAmount() { return getRepairCost(); }
    public void setRepairCostAmount(int to) { setRepairCost(to); }
    public int getRepairItemCountCost() { return material; }
    public void setRepairItemCountCost(int to) { material = Math.max(0, to); }
    public boolean bypassesEnchantmentLevelRestriction() { return beyond; }
    public void bypassEnchantmentLevelRestriction(boolean to) { beyond = to; }
    // A horse's saddle and armor.
    public ItemStack getSaddle() { return getItem(0); }
    public void setSaddle(ItemStack to) { setItem(0, to); }
    public ItemStack getArmor() { return getItem(1); }
    public void setArmor(ItemStack to) { setItem(1, to); }

    /** What a block or an entity holds, in the slots {@code /item} knows them by. */
    public static final class Held extends Slots {
        @Override public void setMaxStackSize(int to) { super.setMaxStackSize(to); }
        @Override public ItemStack getItem(int slot) { return super.getItem(slot); }
        @Override public void setItem(int slot, ItemStack to) { super.setItem(slot, to); }
        @Override public boolean contains(ItemStack what) { return super.contains(what); }
        @Override public boolean contains(ItemStack what, int stacks) { return super.contains(what, stacks); }
        @Override public boolean containsAtLeast(ItemStack what, int atLeast) { return super.containsAtLeast(what, atLeast); }
        @Override public HashMap<Integer, ItemStack> all(ItemStack what) { return super.all(what); }
        @Override public int first(ItemStack what) { return super.first(what); }
        @Override public void remove(ItemStack what) { super.remove(what); }
        @Override public void clear(int slot) { super.clear(slot); }
        @Override public InventoryHolder getHolder(boolean snapshot) { return super.getHolder(snapshot); }
        @Override public ListIterator<ItemStack> iterator(int from) { return super.iterator(from); }
        private final String who;
        private final int first, size;
        private final InventoryType type;
        private final InventoryHolder holder;
        private final Location at;
        final Inventory api;

        Held(String who, int first, int size, InventoryType type, InventoryHolder holder, Location at) {
            this.who = who;
            this.first = first;
            this.size = size;
            this.type = type;
            this.holder = holder;
            this.at = at;
            this.api = Stub.of(kind(type), this);
        }

        static Class<? extends Inventory> kind(InventoryType type) {
            return switch (type) {
                case FURNACE, BLAST_FURNACE, SMOKER -> org.bukkit.inventory.FurnaceInventory.class;
                case BREWING -> org.bukkit.inventory.BrewerInventory.class;
                case LECTERN -> org.bukkit.inventory.LecternInventory.class;
                case CRAFTER -> org.bukkit.inventory.CrafterInventory.class;
                case JUKEBOX -> org.bukkit.inventory.JukeboxInventory.class;
                case DECORATED_POT -> org.bukkit.inventory.DecoratedPotInventory.class;
                case CHISELED_BOOKSHELF -> org.bukkit.inventory.ChiseledBookshelfInventory.class;
                default -> Inventory.class;
            };
        }

        @Override public int getSize() { return size; }

        @Override Items.Stack read(int slot) {
            String got = Game.ask("slot", who, String.valueOf(first + slot));
            return got.isEmpty() ? null : Items.read(got);
        }

        @Override Items.Stack[] readAll() {
            Items.Stack[] out = new Items.Stack[size];
            for (String line : Game.ask("slots", who, "").split("\n")) {
                int cut = line.indexOf(' ');
                int slot = cut < 0 ? -1 : Integer.parseInt(line.substring(0, cut)) - first;
                if (slot >= 0 && slot < size) {
                    out[slot] = Items.read(line.substring(cut + 1));
                }
            }
            return out;
        }

        @Override void write(int slot, Items.Stack stack) { Host.backend.ask("put", who, (first + slot) + " " + (stack == null ? "" : stack.text())); }
        @Override public InventoryType getType() { return type; }
        @Override public InventoryHolder getHolder() { return holder; }
        @Override public Location getLocation() { return at == null ? null : at.clone(); }

        @Override public boolean equals(Object other) { return other instanceof Held h && h.who.equals(who) && h.first == first; }
        @Override public int hashCode() { return who.hashCode() + first; }
        @Override public String toString() { return "Inventory{" + type + " of " + who + "}"; }
    }

    /** Two chests side by side, as the one large chest they are opened as. */
    public static final class Pair extends Slots {
        @Override public void setMaxStackSize(int to) { super.setMaxStackSize(to); }
        @Override public ItemStack getItem(int slot) { return super.getItem(slot); }
        @Override public void setItem(int slot, ItemStack to) { super.setItem(slot, to); }
        @Override public boolean contains(ItemStack what) { return super.contains(what); }
        @Override public boolean contains(ItemStack what, int stacks) { return super.contains(what, stacks); }
        @Override public boolean containsAtLeast(ItemStack what, int atLeast) { return super.containsAtLeast(what, atLeast); }
        @Override public HashMap<Integer, ItemStack> all(ItemStack what) { return super.all(what); }
        @Override public int first(ItemStack what) { return super.first(what); }
        @Override public void remove(ItemStack what) { super.remove(what); }
        @Override public void clear(int slot) { super.clear(slot); }
        @Override public InventoryHolder getHolder(boolean snapshot) { return super.getHolder(snapshot); }
        @Override public ListIterator<ItemStack> iterator(int from) { return super.iterator(from); }
        private final Snapshot left, right;
        private final Slots a, b;
        final org.bukkit.inventory.DoubleChestInventory api = Stub.of(org.bukkit.inventory.DoubleChestInventory.class, this);

        Pair(Snapshot left, Snapshot right) {
            this.left = left;
            this.right = right;
            this.a = (Slots) Stub.behind(left.getBlockInventory());
            this.b = (Slots) Stub.behind(right.getBlockInventory());
        }

        @Override public int getSize() { return 54; }
        @Override Items.Stack read(int slot) { return slot < 27 ? a.read(slot) : b.read(slot - 27); }
        @Override void write(int slot, Items.Stack stack) { if (slot < 27) a.write(slot, stack); else b.write(slot - 27, stack); }
        @Override Items.Stack[] readAll() { Items.Stack[] out = Arrays.copyOf(a.readAll(), 54); System.arraycopy(b.readAll(), 0, out, 27, 27); return out; }
        public Inventory getLeftSide() { return left.getBlockInventory(); }
        public Inventory getRightSide() { return right.getBlockInventory(); }
        @Override public InventoryHolder getHolder() { return new org.bukkit.block.DoubleChest(api); }
        @Override public Location getLocation() { return left.getLocation().add(right.getLocation()).multiply(0.5); }
        @Override public boolean equals(Object other) { return other instanceof Pair p && p.a.equals(a); }
        @Override public int hashCode() { return a.hashCode(); }
    }

    /** What is in a box that is itself an item. */
    public static final class OfItem extends Slots {
        @Override public void setMaxStackSize(int to) { super.setMaxStackSize(to); }
        @Override public ItemStack getItem(int slot) { return super.getItem(slot); }
        @Override public void setItem(int slot, ItemStack to) { super.setItem(slot, to); }
        @Override public boolean contains(ItemStack what) { return super.contains(what); }
        @Override public boolean contains(ItemStack what, int stacks) { return super.contains(what, stacks); }
        @Override public boolean containsAtLeast(ItemStack what, int atLeast) { return super.containsAtLeast(what, atLeast); }
        @Override public HashMap<Integer, ItemStack> all(ItemStack what) { return super.all(what); }
        @Override public int first(ItemStack what) { return super.first(what); }
        @Override public void remove(ItemStack what) { super.remove(what); }
        @Override public void clear(int slot) { super.clear(slot); }
        @Override public InventoryHolder getHolder(boolean snapshot) { return super.getHolder(snapshot); }
        @Override public ListIterator<ItemStack> iterator(int from) { return super.iterator(from); }
        private final Meta item;
        private final int size;
        private final InventoryType type;
        private final InventoryHolder holder;
        final Inventory api = Stub.of(Inventory.class, this);

        OfItem(Meta item, int size, InventoryType type, InventoryHolder holder) { this.item = item; this.size = size; this.type = type; this.holder = holder; }
        @Override public int getSize() { return size; }
        @Override Items.Stack read(int slot) { return item.contents().get(slot); }
        @Override void write(int slot, Items.Stack stack) { var all = item.contents(); if (stack == null) all.remove(slot); else all.put(slot, stack); item.contents(all); }
        @Override public InventoryType getType() { return type; }
        @Override public InventoryHolder getHolder() { return holder; }
    }
}
